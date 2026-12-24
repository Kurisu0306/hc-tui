// Derived from herdr src/kitty_graphics.rs (Apache-2.0).
//! Host-side kitty graphics state: uploads, placements, bounded off-screen
//! LRU retention, and 256-bit content-addressed pixel deduplication.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use hc_vt::{KittyFormat, KittyImageInfo};

use super::clip::{Clipped, clip};
use super::occlusion::{Occlusion, PlacementCells};
use super::{Wanted, encode, sha256};

/// Host image ids start here, clear of ids other programs on the host
/// terminal tend to pick.
const FIRST_HOST_IMAGE_ID: u32 = 10_000;
/// Bounded off-screen retention matching pinned herdr 0.9.5: scrolling an
/// image out and back reuses its upload without retransmitting pixels.
pub(super) const MAX_OFFSCREEN_IMAGES: usize = 16;
pub(super) const MAX_OFFSCREEN_BYTES: usize = 64 * 1024 * 1024;
/// Upper bound on cached `(pane, program_image_id)` source aliases so
/// programs that retransmit identical pixels under fresh implicit ids
/// never grow the alias table unboundedly.
pub(super) const MAX_SOURCE_ALIASES: usize = 64;

type ImageKey = (String, u32);
type PlacementKey = (String, u32, u32, u32, u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ContentKey {
    width: u32,
    height: u32,
    format: KittyFormat,
    byte_len: usize,
    digest: [u8; 32],
}

impl ContentKey {
    fn from_pixels(info: KittyImageInfo, data: &[u8]) -> Self {
        Self {
            width: info.width,
            height: info.height,
            format: info.format,
            byte_len: data.len(),
            digest: sha256::digest(data),
        }
    }
}

#[derive(Debug, Clone)]
struct SourceBinding {
    info: KittyImageInfo,
    host_id: u32,
    last_used: u64,
}

#[derive(Debug)]
struct HostAsset {
    content: ContentKey,
    bytes: usize,
    visible_refs: usize,
    /// Placement ids are scoped to their host image, counting from 1.
    next_placement: u32,
}

#[derive(Debug)]
struct HostPlacement {
    host_id: u32,
    host_placement_id: u32,
    shown: (Clipped, i32),
}

/// What the host terminal holds for us, and the commands to bring it in
/// line with a frame.
#[derive(Debug, Default)]
pub(crate) struct HostGraphics {
    /// Cached `(pane, program_image_id) -> host_id` fast-path bindings.
    sources: BTreeMap<ImageKey, SourceBinding>,
    /// Every image currently resident on the host terminal (visible + off-screen LRU).
    assets: BTreeMap<u32, HostAsset>,
    /// Content-addressed index for deduplicating identical pixel uploads.
    by_content: HashMap<ContentKey, Vec<u32>>,
    /// Currently visible placements on the host terminal.
    placements: BTreeMap<PlacementKey, HostPlacement>,
    /// Invisible host assets retained for instant scroll-back (oldest at front).
    offscreen: VecDeque<u32>,
    next_image: u32,
    frame_tick: u64,
}

impl HostGraphics {
    /// Appends commands that make the host show exactly `frame`. `load`
    /// borrows raw pixels only when a source is new or its `KittyImageInfo`
    /// changed; if `load` does not invoke the visitor, the placement waits
    /// for the next frame.
    pub(crate) fn encode_into<L>(
        &mut self,
        out: &mut Vec<u8>,
        frame: &[Wanted],
        occlusion: &Occlusion,
        mut load: L,
    ) where
        L: FnMut(&Wanted, &mut dyn FnMut(KittyImageInfo, &[u8])),
    {
        self.frame_tick = self.frame_tick.wrapping_add(1);
        let visible: Vec<(&Wanted, Clipped)> = frame
            .iter()
            .filter_map(|wanted| clip(wanted).map(|clipped| (wanted, clipped)))
            .collect();
        let cells: Vec<PlacementCells> = visible
            .iter()
            .map(|(wanted, clipped)| PlacementCells {
                x: clipped.x,
                y: clipped.y,
                cols: clipped.cols,
                rows: clipped.rows,
                overlay_content: wanted.overlay_content,
            })
            .collect();
        let pieces = occlusion.frame_pieces(&cells);

        // Sources whose placements are all fully occluded this frame.
        // They keep their host cache entries but defer uploads: there is
        // nothing to draw, so new pixels are not worth the transmission.
        let mut shown: HashSet<ImageKey> = HashSet::new();
        for ((wanted, _), piece_list) in visible.iter().zip(pieces.iter()) {
            if !piece_list.is_empty() {
                shown.insert(image_key(wanted));
            }
        }

        // Phase 2: resolve every distinct wanted source to a host asset.
        let mut resolved: BTreeMap<ImageKey, u32> = BTreeMap::new();
        for (wanted, _) in &visible {
            let key = image_key(wanted);
            if resolved.contains_key(&key) {
                continue;
            }
            let forbidden = equal_z_overlap_hosts(&key, &visible, &resolved);
            let hidden = !shown.contains(&key);
            if let Some(host_id) =
                self.resolve_source(&key, wanted, &forbidden, hidden, &mut load, out)
            {
                resolved.insert(key, host_id);
            }
        }

        // Phase 3: build next frame's desired placements, one per visible
        // piece after occlusion.
        let mut wanted_placements = Vec::with_capacity(visible.len());
        let mut wanted_keys: HashMap<PlacementKey, u32> = HashMap::with_capacity(visible.len());
        for ((wanted, clipped), pieces) in visible.iter().zip(pieces) {
            let Some(&host_id) = resolved.get(&image_key(wanted)) else {
                continue;
            };
            for (index, grid_piece) in pieces.into_iter().enumerate() {
                let cropped = super::clip::piece(
                    *clipped,
                    grid_piece,
                    wanted.cell,
                    (wanted.image.width, wanted.image.height),
                );
                let key = placement_key(wanted, index as u32);
                wanted_keys.insert(key.clone(), host_id);
                wanted_placements.push((key, host_id, cropped, wanted.placement.z));
            }
        }

        // Phase 4: delete vanished or rebound placements using their previous host id.
        self.placements.retain(|key, placement| {
            let keep = wanted_keys.get(key) == Some(&placement.host_id);
            if !keep {
                encode::delete_placement(out, placement.host_id, placement.host_placement_id);
            }
            keep
        });

        // Phase 5 & 6: emit new or moved placements.
        for (key, host_id, clipped, z) in wanted_placements {
            if let Some(held) = self.placements.get_mut(&key) {
                if held.shown == (clipped, z) {
                    continue;
                }
                encode::place(out, host_id, held.host_placement_id, z, clipped);
                held.shown = (clipped, z);
            } else if let Some(host_placement_id) = self.alloc_placement_id(host_id) {
                encode::place(out, host_id, host_placement_id, z, clipped);
                self.placements.insert(
                    key,
                    HostPlacement {
                        host_id,
                        host_placement_id,
                        shown: (clipped, z),
                    },
                );
            }
        }

        // Phase 7: update visible refcounts, move invisible assets to LRU, and trim.
        self.reconcile_offscreen(out);
        self.prune_source_aliases();
    }

    /// Test convenience wrapper around [`Self::encode_into`] with no
    /// occlusion.
    #[cfg(test)]
    pub(crate) fn encode(
        &mut self,
        frame: &[Wanted],
        load: &mut dyn FnMut(&Wanted) -> Option<hc_vt::KittyImage>,
    ) -> Vec<u8> {
        self.encode_with_occlusion(frame, &Occlusion::default(), load)
    }

    /// Test wrapper around [`Self::encode_into`] with overlays covering
    /// the frame.
    #[cfg(test)]
    pub(crate) fn encode_with_occlusion(
        &mut self,
        frame: &[Wanted],
        occlusion: &Occlusion,
        load: &mut dyn FnMut(&Wanted) -> Option<hc_vt::KittyImage>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode_into(&mut out, frame, occlusion, |wanted, visit| {
            if let Some(image) = load(wanted) {
                visit(image.info, &image.data);
            }
        });
        out
    }

    /// Appends commands that free every unique image this client uploaded
    /// (both visible and cached off-screen), then forgets all state.
    pub(crate) fn release_all_into(&mut self, out: &mut Vec<u8>) {
        for &host_id in self.assets.keys() {
            encode::delete_image(out, host_id);
        }
        self.sources.clear();
        self.assets.clear();
        self.by_content.clear();
        self.placements.clear();
        self.offscreen.clear();
    }

    /// Commands that free every image this client uploaded, then forget them.
    pub(crate) fn release_all(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.release_all_into(&mut out);
        out
    }

    #[cfg(test)]
    pub(super) fn counts(&self) -> (usize, usize, usize) {
        (self.assets.len(), self.offscreen.len(), self.sources.len())
    }

    /// `hidden` marks a source whose placements are all fully occluded:
    /// existing cache entries still resolve (keeping their off-screen
    /// semantics), but pixels absent from the host are not uploaded yet.
    fn resolve_source<L>(
        &mut self,
        key: &ImageKey,
        wanted: &Wanted,
        forbidden: &[u32],
        hidden: bool,
        load: &mut L,
        out: &mut Vec<u8>,
    ) -> Option<u32>
    where
        L: FnMut(&Wanted, &mut dyn FnMut(KittyImageInfo, &[u8])),
    {
        if let Some(binding) = self.sources.get_mut(key)
            && binding.info == wanted.image
            && self.assets.contains_key(&binding.host_id)
            && !forbidden.contains(&binding.host_id)
        {
            let host_id = binding.host_id;
            binding.last_used = self.frame_tick;
            self.offscreen.retain(|&id| id != host_id);
            return Some(host_id);
        }
        let mut resolved = None;
        load(wanted, &mut |info, data| {
            if data.is_empty() {
                return;
            }
            let content = ContentKey::from_pixels(info, data);
            if let Some(host_id) = self.find_content_asset(&content, forbidden) {
                self.offscreen.retain(|&id| id != host_id);
                resolved = Some(host_id);
                return;
            }
            if hidden {
                // New pixels for a fully occluded image: defer the upload
                // until occlusion lifts instead of paying for invisible bytes.
                return;
            }
            let host_id = self.alloc_image_id();
            encode::upload(out, host_id, (info.width, info.height), info.format, data);
            self.assets.insert(
                host_id,
                HostAsset {
                    content,
                    bytes: data.len(),
                    visible_refs: 0,
                    next_placement: 0,
                },
            );
            self.by_content.entry(content).or_default().push(host_id);
            resolved = Some(host_id);
        });
        match resolved {
            Some(host_id) => {
                self.sources.insert(
                    key.clone(),
                    SourceBinding {
                        info: wanted.image,
                        host_id,
                        last_used: self.frame_tick,
                    },
                );
                Some(host_id)
            }
            None => {
                if self
                    .sources
                    .get(key)
                    .is_some_and(|b| b.info != wanted.image)
                {
                    self.sources.remove(key);
                }
                None
            }
        }
    }

    fn find_content_asset(&self, content: &ContentKey, forbidden: &[u32]) -> Option<u32> {
        self.by_content
            .get(content)?
            .iter()
            .copied()
            .find(|id| self.assets.contains_key(id) && !forbidden.contains(id))
    }

    fn alloc_image_id(&mut self) -> u32 {
        loop {
            self.next_image = if self.next_image < FIRST_HOST_IMAGE_ID {
                FIRST_HOST_IMAGE_ID
            } else {
                self.next_image.wrapping_add(1).max(FIRST_HOST_IMAGE_ID)
            };
            if !self.assets.contains_key(&self.next_image) {
                return self.next_image;
            }
        }
    }

    fn alloc_placement_id(&mut self, host_id: u32) -> Option<u32> {
        loop {
            let candidate = {
                let asset = self.assets.get_mut(&host_id)?;
                asset.next_placement = asset.next_placement.wrapping_add(1).max(1);
                asset.next_placement
            };
            let in_use = self
                .placements
                .values()
                .any(|p| p.host_id == host_id && p.host_placement_id == candidate);
            if !in_use {
                return Some(candidate);
            }
        }
    }

    fn reconcile_offscreen(&mut self, out: &mut Vec<u8>) {
        for asset in self.assets.values_mut() {
            asset.visible_refs = 0;
        }
        for placement in self.placements.values() {
            if let Some(asset) = self.assets.get_mut(&placement.host_id) {
                asset.visible_refs += 1;
            }
        }
        self.offscreen
            .retain(|id| self.assets.get(id).is_some_and(|a| a.visible_refs == 0));

        let mut immediate_evict = Vec::new();
        for (&host_id, asset) in &self.assets {
            if asset.visible_refs > 0 || self.offscreen.contains(&host_id) {
                continue;
            }
            if asset.bytes > MAX_OFFSCREEN_BYTES {
                immediate_evict.push(host_id);
            } else {
                self.offscreen.push_back(host_id);
            }
        }
        for host_id in immediate_evict {
            self.evict_asset(host_id, out);
        }

        let mut offscreen_bytes: usize = self
            .offscreen
            .iter()
            .filter_map(|id| self.assets.get(id))
            .map(|asset| asset.bytes)
            .sum();
        while self.offscreen.len() > MAX_OFFSCREEN_IMAGES || offscreen_bytes > MAX_OFFSCREEN_BYTES {
            let Some(host_id) = self.offscreen.pop_front() else {
                break;
            };
            if let Some(bytes) = self.evict_asset(host_id, out) {
                offscreen_bytes = offscreen_bytes.saturating_sub(bytes);
            }
        }
    }

    fn evict_asset(&mut self, host_id: u32, out: &mut Vec<u8>) -> Option<usize> {
        let asset = self.assets.remove(&host_id)?;
        encode::delete_image(out, host_id);
        if let Some(ids) = self.by_content.get_mut(&asset.content) {
            ids.retain(|&id| id != host_id);
            if ids.is_empty() {
                self.by_content.remove(&asset.content);
            }
        }
        self.sources.retain(|_, binding| binding.host_id != host_id);
        Some(asset.bytes)
    }

    fn prune_source_aliases(&mut self) {
        if self.sources.len() <= MAX_SOURCE_ALIASES {
            return;
        }
        let current = self.frame_tick;
        let mut stale: Vec<(u64, ImageKey)> = self
            .sources
            .iter()
            .filter(|(_, binding)| binding.last_used != current)
            .map(|(key, binding)| (binding.last_used, key.clone()))
            .collect();
        stale.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let excess = self.sources.len().saturating_sub(MAX_SOURCE_ALIASES);
        for (_, key) in stale.into_iter().take(excess) {
            self.sources.remove(&key);
        }
    }
}

/// Host asset ids already claimed this frame by another source whose
/// placement overlaps `key` at the same z-index — Kitty breaks equal-z
/// stacking ties by image id, so overlapping sources keep distinct assets.
fn equal_z_overlap_hosts(
    key: &ImageKey,
    visible: &[(&Wanted, Clipped)],
    resolved: &BTreeMap<ImageKey, u32>,
) -> Vec<u32> {
    let mut forbidden = Vec::new();
    for (w1, c1) in visible {
        if &image_key(w1) != key {
            continue;
        }
        for (w2, c2) in visible {
            let other = image_key(w2);
            if &other == key || w1.placement.z != w2.placement.z {
                continue;
            }
            if rects_overlap(*c1, *c2)
                && let Some(&host_id) = resolved.get(&other)
                && !forbidden.contains(&host_id)
            {
                forbidden.push(host_id);
            }
        }
    }
    forbidden
}

fn rects_overlap(a: Clipped, b: Clipped) -> bool {
    let ax1 = u32::from(a.x);
    let ay1 = u32::from(a.y);
    let ax2 = ax1.saturating_add(a.cols);
    let ay2 = ay1.saturating_add(a.rows);
    let bx1 = u32::from(b.x);
    let by1 = u32::from(b.y);
    let bx2 = bx1.saturating_add(b.cols);
    let by2 = by1.saturating_add(b.rows);
    ax1 < bx2 && bx1 < ax2 && ay1 < by2 && by1 < ay2
}

fn image_key(wanted: &Wanted) -> ImageKey {
    (wanted.pane.clone(), wanted.image.id)
}

fn placement_key(wanted: &Wanted, piece: u32) -> PlacementKey {
    (
        wanted.pane.clone(),
        wanted.image.id,
        wanted.placement.placement_id,
        wanted.duplicate,
        piece,
    )
}
