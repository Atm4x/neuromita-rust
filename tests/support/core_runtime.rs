//! ApplicationLifecycle owns one process-wide Core. Share this lock across the entire
//! integration binary, including modules that previously ran in their own processes.
use neuromita::app::ApplicationLifecycle;
use std::time::Duration;
use tokio::time::timeout;

pub(crate) struct CoreTestLock(tokio::sync::Mutex<()>);

impl CoreTestLock {
    pub(crate) async fn lock(&self) -> tokio::sync::MutexGuard<'_, ()> {
        let guard = self.0.lock().await;
        // A panic drops the test guard before asynchronous Core shutdown completes.
        timeout(
            Duration::from_secs(10),
            ApplicationLifecycle::wait_stopped(),
        )
        .await
        .expect("previous test did not release Core");
        guard
    }
}

pub(crate) static TEST_LOCK: CoreTestLock = CoreTestLock(tokio::sync::Mutex::const_new(()));
