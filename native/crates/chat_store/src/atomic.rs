//! `write_atomic` (docs/native-chat.md, D5): a file replaced whole, but only
//! if it is still the revision the writer read, as Electron's `saveNote`
//! checks before writing a conversation note.

use sha2::{Digest, Sha256};
use std::io;
use std::path::Path;

/// A file's state when read: length and content hash (mtimes alone miss
/// edits within the same tick).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revision {
    pub len: u64,
    pub hash: [u8; 32],
}

impl Revision {
    pub fn of(bytes: &[u8]) -> Revision {
        Revision { len: bytes.len() as u64, hash: Sha256::digest(bytes).into() }
    }
}

#[derive(Debug)]
pub enum WriteError {
    /// The file changed since it was read (or appeared, when it wasn't there).
    Conflict,
    Io(io::Error),
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WriteError::Conflict => write!(f, "The file changed on disk since it was read."),
            WriteError::Io(error) => write!(f, "{error}"),
        }
    }
}

/// The file's text and revision; `None` when it doesn't exist.
pub fn read_revision(path: &Path) -> io::Result<Option<(String, Revision)>> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let revision = Revision::of(&bytes);
            Ok(Some((String::from_utf8_lossy(&bytes).into_owned(), revision)))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Replaces `path` with `bytes` if it is still `expected` (`None`: it must
/// not exist). Returns the new revision.
pub fn write_atomic(path: &Path, bytes: &[u8], expected: Option<&Revision>) -> Result<Revision, WriteError> {
    let current = read_revision(path).map_err(WriteError::Io)?.map(|(_, r)| r);
    if current.as_ref() != expected {
        return Err(WriteError::Conflict);
    }
    super::write_file(path, bytes).map_err(WriteError::Io)?;
    Ok(Revision::of(bytes))
}
