// Both archive formats must support round-tripping the same session. Bound
// the number of files independently of the decoded and serialized byte budgets.
const MAX_SESSION_ASSETS: usize = 4_096;

pub mod archive;
pub mod assets;
pub(crate) mod memory_backup;
#[cfg(feature = "sqlite-system")]
mod sqlite;

#[cfg(feature = "sqlite-system")]
pub use sqlite::{
    DerivedIndexDrift, DerivedIndexPreview, PythonHardcoreImport, PythonHardcoreOwner,
    SqliteTimelineRepository, VerifiedTimelineBackup, VerifiedTimelineRestore,
};

pub mod python_archive;

#[cfg(feature = "sqlite-system")]
pub(crate) use sqlite::SqliteKnowledgeDispatchLease;
