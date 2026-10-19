//! Sites' local storage from other browsers, on its way into the engine's
//! profile (`ne_profile_import_local_storage`, through the storage
//! service, which keeps it in LevelDB). Keys and values are DOMStrings:
//! UTF-16 code units, unpaired surrogates and all, as pages stored them.
//!
//! **Never log keys or values**, which hold sign-in tokens; nor origins,
//! which are the user's history. Counts only.

/// One origin's local storage.
#[derive(Clone, PartialEq, Eq)]
pub struct OriginStorage {
    /// `"https://example.com"`, with `:port` when it isn't the scheme's.
    pub origin: String,
    pub items: Vec<(Vec<u16>, Vec<u16>)>,
}

impl std::fmt::Debug for OriginStorage {
    /// Without the items.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OriginStorage").field("origin", &self.origin).field("items", &self.items.len()).finish()
    }
}

/// What a store did with a batch (`ne_storage_import_result`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StorageWrite {
    /// Origins written to.
    pub origins: u64,
    /// Keys new to their origin.
    pub added: u64,
    /// Keys whose value was replaced.
    pub updated: u64,
    /// Keys the origin had with the same value.
    pub unchanged: u64,
    /// Keys with another value here, left alone (not overwriting).
    pub kept: u64,
    /// Refused (over the origin's quota).
    pub refused: u64,
    /// Not a web origin; its items were left out.
    pub invalid_origins: u64,
}

impl std::ops::AddAssign for StorageWrite {
    fn add_assign(&mut self, other: Self) {
        self.origins += other.origins;
        self.added += other.added;
        self.updated += other.updated;
        self.unchanged += other.unchanged;
        self.kept += other.kept;
        self.refused += other.refused;
        self.invalid_origins += other.invalid_origins;
    }
}

/// Where imported local storage goes. Called on the import's background
/// thread; blocks until the batch is written (and flushed).
pub trait LocalStorageStore: Send + Sync {
    /// Whether it can take data now; the reason it can't, for the dialog.
    fn ready(&self) -> Result<(), String>;
    /// Writes one batch of origins. With `overwrite`, an imported value
    /// replaces a different one already here; without, the one here stays.
    fn write(&self, origins: &[OriginStorage], overwrite: bool) -> Result<StorageWrite, String>;
}
