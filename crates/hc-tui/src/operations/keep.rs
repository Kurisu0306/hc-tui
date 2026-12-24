//! Peek keep-as-tab: adopt a terminal into a fresh tab of a space.
use super::adoption;
use super::rpc::update;
use super::*;
use hc_proto::client::Client;
use serde_json::json;

/// The write path of `Action::PeekKeep`, after its incarnation check: with a
/// `promotion`, agree the space's adoption first (`adoption::agree`) so the
/// terminal is labelled with the agreed identity, never the proposed one;
/// then label the terminal, apply the layout edit and keep it.
///
/// Any error before the label write leaves the terminal unlabelled. Without
/// a promotion the calls are exactly those of a keep into a space that is
/// already labelled.
pub(super) async fn run(
    client: &Client,
    (mut edit, terminal): (Edit, String),
    mut labels: BTreeMap<String, String>,
    mut order: Vec<String>,
    promotion: Option<Box<Promotion>>,
) -> Result<Outcome, String> {
    if let Some(promotion) = &promotion {
        adoption::agree(client, promotion, &mut edit, &mut labels, &mut order).await?;
    }
    client
        .call(
            "terminal.label",
            Some(json!({"terminal":terminal,"labels":labels})),
        )
        .await
        .map_err(|e| e.to_string())?;
    if let Change::NewTab { terminal: id, .. } = &mut edit.change {
        *id = terminal.clone();
    }
    let tab_local = edit::local_key(&edit.tab)
        .ok_or("Invalid keep tab identity")?
        .to_owned();
    let mut written = update(client, |document| {
        edit.apply(document)?;
        let order = document
            .order
            .entry(edit.space.clone())
            .or_insert(order.clone());
        if !order.contains(&tab_local) {
            order.push(tab_local.clone());
        }
        Ok(())
    })
    .await?;
    client
        .call(
            "terminal.keep",
            Some(json!({"terminal":terminal,"keep":true})),
        )
        .await
        .map_err(|e| e.to_string())?;
    written.local_effect = LocalLayoutEffect {
        focus: Some(terminal),
        claim_focus: true,
        geometry_changed: true,
        ..Default::default()
    };
    Ok(Outcome::Written(Box::new(written)))
}
