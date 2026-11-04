//! A PDF's bytes, shared by the rasterizer and the PDF.js model.
//!
//! On APFS the file is cloned (`clonefile`, copy-on-write: instant, and the
//! clone never changes when the vault's file is rewritten) into the
//! temporary folder and the clone is mapped privately, then unlinked. The
//! mapping is file-backed and clean, so it costs no memory footprint until
//! pages are read, and the kernel can drop them again under pressure; a
//! 166 MB manual no longer takes 166 MB to open. Where cloning isn't
//! possible (another file system, another volume) the file is read into
//! memory, as before.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

pub struct PdfBytes {
    ptr: *const u8,
    len: usize,
    storage: Storage,
    /// The file's identity when it was loaded (device, inode, size and
    /// modification time): the text index remembers the hash it had, so a
    /// file it has seen isn't hashed again.
    pub identity: Option<String>,
}

enum Storage {
    Owned(#[allow(dead_code)] Vec<u8>),
    /// The clone's descriptor, kept open for [`PdfBytes::read_all`].
    Mapped(std::fs::File),
}

// SAFETY: the bytes are never written through `PdfBytes`; the mapping (or
// vector) lives until the value is dropped.
unsafe impl Send for PdfBytes {}
unsafe impl Sync for PdfBytes {}

impl std::ops::Deref for PdfBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: `len` readable bytes at `ptr` for the value's lifetime.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl Drop for PdfBytes {
    fn drop(&mut self) {
        if matches!(self.storage, Storage::Mapped(_)) && self.len > 0 {
            // SAFETY: the region `map` created.
            unsafe { libc::munmap(self.ptr as *mut libc::c_void, self.len) };
        }
    }
}

impl PdfBytes {
    pub fn from_vec(bytes: Vec<u8>) -> PdfBytes {
        PdfBytes { ptr: bytes.as_ptr(), len: bytes.len(), storage: Storage::Owned(bytes), identity: None }
    }

    /// Whether the bytes are a mapped clone (the footprint doesn't count them).
    pub fn is_mapped(&self) -> bool {
        matches!(self.storage, Storage::Mapped(_))
    }

    /// The file's bytes: a mapped clone where possible, else read.
    pub fn load(path: &Path) -> std::io::Result<PdfBytes> {
        let identity = identity(path);
        #[cfg(target_os = "macos")]
        if let Some(mut mapped) = clone_and_map(path) {
            mapped.identity = identity.filter(|_| mapped.len > 0);
            return Ok(mapped);
        }
        let mut bytes = PdfBytes::from_vec(std::fs::read(path)?);
        bytes.identity = identity;
        Ok(bytes)
    }

    /// Reads every byte once, in order, as fast as the disk allows (to
    /// hash the file): through a read-only mapping of its own with
    /// `MADV_WILLNEED`, as that advice on the private, writable mapping
    /// faults every page in as a private copy (156 MB of footprint for the
    /// manual, where these pages stay clean and shared with it).
    pub fn read_all<T>(&self, read: impl FnOnce(&[u8]) -> T) -> T {
        #[cfg(target_os = "macos")]
        if let Storage::Mapped(file) = &self.storage {
            use std::os::fd::AsRawFd;
            // SAFETY: a fresh read-only mapping of the clone, unmapped
            // before returning; the slice doesn't outlive it.
            unsafe {
                let ptr = libc::mmap(std::ptr::null_mut(), self.len, libc::PROT_READ, libc::MAP_SHARED, file.as_raw_fd(), 0);
                if ptr != libc::MAP_FAILED {
                    libc::madvise(ptr, self.len, libc::MADV_SEQUENTIAL);
                    libc::madvise(ptr, self.len, libc::MADV_WILLNEED);
                    let result = read(std::slice::from_raw_parts(ptr as *const u8, self.len));
                    libc::munmap(ptr, self.len);
                    return result;
                }
            }
        }
        read(self)
    }
}

fn identity(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    Some(format!("{}:{}:{}:{}.{}", meta.dev(), meta.ino(), meta.size(), meta.mtime(), meta.mtime_nsec()))
}

#[cfg(target_os = "macos")]
fn clone_and_map(path: &Path) -> Option<PdfBytes> {
    use std::os::unix::ffi::OsStrExt;
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let clone = std::env::temp_dir().join(format!("notolibra-pdf-{}-{}.pdf", std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed)));
    let source = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let target = std::ffi::CString::new(clone.as_os_str().as_bytes()).ok()?;
    // SAFETY: plain system calls on owned C strings; every result is checked
    // and the clone is unlinked whatever happens.
    unsafe {
        if libc::clonefile(source.as_ptr(), target.as_ptr(), 0) != 0 {
            return None;
        }
        let fd = libc::open(target.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
        libc::unlink(target.as_ptr());
        if fd < 0 {
            return None;
        }
        use std::os::fd::FromRawFd;
        let file = std::fs::File::from_raw_fd(fd);
        let mut stat: libc::stat = std::mem::zeroed();
        let len = if libc::fstat(fd, &mut stat) == 0 { stat.st_size as usize } else { 0 };
        if len == 0 {
            return None;
        }
        // Private and writable: a stray write copies its page rather than
        // faulting; nothing writes.
        let ptr = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE, fd, 0);
        if ptr == libc::MAP_FAILED {
            return None;
        }
        Some(PdfBytes { ptr: ptr as *const u8, len, storage: Storage::Mapped(file), identity: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mapped_clone_keeps_its_bytes_when_the_file_changes() {
        let dir = std::env::temp_dir().join(format!("notolibra-pdf-bytes-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("a.pdf");
        std::fs::write(&file, b"%PDF-1.4 first").unwrap();
        let bytes = PdfBytes::load(&file).unwrap();
        std::fs::write(&file, b"changed").unwrap();
        assert_eq!(&*bytes, b"%PDF-1.4 first");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
