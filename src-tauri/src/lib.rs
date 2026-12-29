#[cfg(feature = "desktop")]
mod desktop;
pub mod environment;
pub mod planner;
pub mod service;
pub mod storage;
#[cfg(feature = "desktop")]
pub use desktop::run;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn redirected(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Identity {
    pub user: String,
    pub account: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Paths {
    pub home: PathBuf,
    pub sqlite: PathBuf,
    pub cc: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    pub paths: Paths,
    pub provider: String,
    pub provider_id: String,
    pub provider_name: Option<String>,
    pub endpoint: String,
    pub endpoint_display: String,
    pub(crate) api_revision: String,
    pub managed_account_id: Option<String>,
    pub login: Option<Identity>,
    pub email: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Target {
    /// Relay sync preserves each segment's and index row's own attribution.
    pub accounts: Option<Accounts>,
    pub follow_archived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Accounts {
    pub primary: Identity,
    pub active: Identity,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct FileEdit {
    pub relative: PathBuf,
    pub thread: String,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
    pub size: u64,
    pub modified_ns: u128,
    pub repair: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RowEdit {
    pub id: String,
    pub before: [Option<String>; 3],
    pub after: [Option<String>; 3],
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Plan {
    pub files: Vec<FileEdit>,
    pub rows: Vec<RowEdit>,
    pub shifts: BTreeMap<String, i64>,
    pub(crate) offsets: Option<Vec<storage::OffsetEdit>>,
    pub deferred: Vec<String>,
    pub repairs: usize,
    pub repair_hits: BTreeMap<String, usize>,
    pub active_count: usize,
    pub archived_count: usize,
}

impl Plan {
    pub(crate) fn write_total(&self) -> usize {
        self.active_count
            .saturating_add(self.archived_count)
            .saturating_sub(self.deferred.len())
    }
}
