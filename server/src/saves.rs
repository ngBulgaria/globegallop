//! Progress on its way to the accounts. A save waits here until it is in the
//! database, so one that fails (the database is away) is tried again and
//! nobody loses what they rode.

use std::collections::BTreeMap;
use std::sync::Mutex;

use tracing::warn;

use crate::accounts::{Account, Accounts};
use crate::game::Save;
use crate::locks::lock;

#[derive(Default)]
pub struct SaveQueue {
    /// The newest numbers of each account.
    waiting: Mutex<BTreeMap<i64, Save>>,
    /// Saves go one after the other.
    storing: tokio::sync::Mutex<()>,
}

impl SaveQueue {
    pub fn push(&self, save: Save) {
        lock(&self.waiting)
            .entry(save.account)
            .and_modify(|old| *old = newest(old, &save))
            .or_insert(save);
    }

    pub fn is_empty(&self) -> bool {
        lock(&self.waiting).is_empty()
    }

    /// What is waiting, by account (see [`with_waiting`]).
    pub fn waiting(&self) -> BTreeMap<i64, Save> {
        lock(&self.waiting).clone()
    }

    /// Stores everything waiting. What fails stays for the next time.
    pub async fn store(&self, accounts: &Accounts, now: i64) {
        let _one = self.storing.lock().await;
        for (id, save) in self.waiting() {
            match accounts.save_progress(&save, now).await {
                Ok(_) => {
                    let mut waiting = lock(&self.waiting);
                    // Unless newer numbers came in meanwhile.
                    if waiting.get(&id) == Some(&save) {
                        waiting.remove(&id);
                    }
                }
                // The database refused this one: the others may be fine.
                Err(e @ sqlx::Error::Database(_)) => warn!("saving progress: {e}"),
                Err(e) => {
                    let waiting = lock(&self.waiting).len();
                    warn!(waiting, "saving progress, will try again: {e}");
                    return;
                }
            }
        }
    }
}

/// One save with the newest of both: the numbers only go up.
fn newest(old: &Save, new: &Save) -> Save {
    Save {
        account: new.account,
        progress_m: new.progress_m.max(old.progress_m),
        tally: new.tally.max(old.tally),
        place: new.place.or(old.place),
    }
}

/// The account as it will be once its `waiting` save is stored, so somebody
/// coming back while the database was away goes on from where they were.
pub fn with_waiting(mut account: Account, waiting: &BTreeMap<i64, Save>) -> Account {
    if let Some(save) = waiting.get(&account.id) {
        account.progress_m = account.progress_m.max(save.progress_m);
        account.tally = account.tally.max(save.tally);
        account.place = save.place.or(account.place);
    }
    account
}
