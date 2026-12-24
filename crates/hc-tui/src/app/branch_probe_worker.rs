//! The workspace branch probe's worker: one lane per machine, so a
//! machine that hangs (each ask bound to ~5 s) never holds up another
//! machine's answers. Every lane rides the shared operations opener, so
//! they all share one connection. Asks queued for a lane while it is
//! busy merge and dedupe before it runs them. Nothing here polls: a lane
//! wakes only for an ask.

use super::branch_probe::{Ask, Reply};
use super::branch_probe_wire::{Ran, rev_parse};
use crate::workspace_branch::Answer;
use hc_proto::client::Client;
use hc_proto::watch::OpenRpc;
use std::collections::{BTreeSet, HashMap};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// The dispatcher: routes each queued ask to its machine's lane, starting
/// the lane on its first ask. Aborting it drops the lanes' `JoinSet`,
/// which aborts every lane, hung calls included.
pub(super) fn spawn_worker(
    open: OpenRpc,
    mut requests: mpsc::Receiver<Vec<Ask>>,
    results: mpsc::Sender<Reply>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut lanes: HashMap<Option<String>, mpsc::UnboundedSender<Ask>> = HashMap::new();
        let mut tasks = JoinSet::new();
        while let Some(asks) = requests.recv().await {
            for ask in asks {
                let lane = lanes.entry(ask.machine.clone()).or_insert_with(|| {
                    // Unbounded so a hung lane never blocks the dispatcher;
                    // asks only arrive on the tick's triggers.
                    let (tx, rx) = mpsc::unbounded_channel();
                    tasks.spawn(run_lane(open.clone(), rx, results.clone()));
                    tx
                });
                if lane.send(ask).is_err() {
                    // The lane ended: the app stopped taking replies.
                    return;
                }
            }
        }
    })
}

/// One machine's asks, one at a time: queued asks merge and dedupe, the
/// first opens the shared opener, one cached client afterwards, reopened
/// on death with a fresh refusal memory.
async fn run_lane(
    open: OpenRpc,
    mut asks: mpsc::UnboundedReceiver<Ask>,
    results: mpsc::Sender<Reply>,
) {
    let mut client: Option<Client> = None;
    let mut refused = false;
    while let Some(first) = asks.recv().await {
        let mut batch = BTreeSet::from([first]);
        while let Ok(more) = asks.try_recv() {
            batch.insert(more);
        }
        if client.as_ref().is_none_or(Client::is_closed) {
            refused = false;
            client = open().await.ok();
        }
        for ask in batch {
            let answer = match client.as_ref() {
                None => Answer::UNKNOWN,
                Some(_) if refused => Answer::NONE,
                Some(conn) => match rev_parse(conn, &ask.machine, &ask.cwd).await {
                    Ran::Answered(answer) => answer,
                    Ran::Refused => {
                        refused = true;
                        Answer::NONE
                    }
                    Ran::Failed => Answer::UNKNOWN,
                },
            };
            if results.send(Reply { ask, answer }).await.is_err() {
                return;
            }
        }
    }
}
