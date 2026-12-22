//! Something worked out from the database and kept for a while, for pages
//! that many people ask for often.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::Mutex;

/// A value, worked out again once it is too old or [`Fresh::forget`]
/// was called. Only one asks the database at a time, the others wait for it;
/// what was being worked out when it was forgotten isn't kept.
pub(crate) struct Fresh<T> {
    /// Goes up with every [`Fresh::forget`].
    version: AtomicU64,
    /// The version it belongs to, when it was worked out (seconds), the value.
    kept: Mutex<Option<(u64, i64, Arc<T>)>>,
}

impl<T> Default for Fresh<T> {
    fn default() -> Self {
        Self {
            version: AtomicU64::new(0),
            kept: Mutex::new(None),
        }
    }
}

impl<T> Fresh<T> {
    pub(crate) fn forget(&self) {
        self.version.fetch_add(1, Ordering::SeqCst);
    }

    /// The value at `now` (seconds), at most `ttl` seconds old; `work` makes
    /// a new one and doesn't run otherwise. Don't hold a database connection
    /// while calling: `work` needs one of the few there are.
    pub(crate) async fn get<E>(
        &self,
        now: i64,
        ttl: i64,
        work: impl Future<Output = Result<T, E>>,
    ) -> Result<Arc<T>, E> {
        let mut kept = self.kept.lock().await;
        let version = self.version.load(Ordering::SeqCst);
        if let Some((of, at, value)) = &*kept
            && *of == version
            && (*at..*at + ttl).contains(&now)
        {
            return Ok(value.clone());
        }
        let value = Arc::new(work.await?);
        *kept = Some((version, now, value.clone()));
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn get(f: &Fresh<u32>, now: i64, value: u32) -> u32 {
        *f.get(now, 5, async { Ok::<_, ()>(value) }).await.unwrap()
    }

    #[tokio::test]
    async fn kept_until_too_old_or_forgotten() {
        let f = Fresh::default();
        assert_eq!(get(&f, 100, 1).await, 1);
        assert_eq!(get(&f, 104, 2).await, 1, "still fresh");
        assert_eq!(get(&f, 105, 3).await, 3);
        f.forget();
        assert_eq!(get(&f, 105, 4).await, 4);
        assert_eq!(f.get(200, 5, async { Err(()) }).await, Err(()));
        assert_eq!(get(&f, 200, 5).await, 5, "a failure isn't kept");
    }

    #[tokio::test]
    async fn forgotten_while_worked_out_is_not_kept() {
        let f = Fresh::default();
        let old = f.get(100, 5, async {
            f.forget(); // the data changed after it was read
            Ok::<_, ()>(1)
        });
        assert_eq!(*old.await.unwrap(), 1);
        assert_eq!(get(&f, 100, 2).await, 2);
    }
}
