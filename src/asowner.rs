//! Root's work in a folder that belongs to somebody else (Round 66).
//!
//! The web agent runs as root and reads and writes in the node's data folder, which is the node
//! account's: whoever broke into the node's process could put a link where root writes next
//! (`ports.tmp` → `/etc/shadow`), and get the file it points to written, and given to the account.
//! So the agent does its work there as the folder's owner: on a thread of its own whose file
//! system identity (`setfsuid`, `setfsgid`, no other groups) is the owner's. The kernel then
//! checks every open, link and rename as if the owner had asked, and takes root's override of file
//! permissions from the thread with it; a planted link leads nowhere the owner could not go.

use std::{os::unix::fs::MetadataExt, path::Path};

/// The owner of `data`, by number.
fn owner(data: &Path) -> std::io::Result<(u32, u32)> {
    std::fs::symlink_metadata(data).map(|m| (m.uid(), m.gid()))
}

/// Runs `f` with the file system rights of `data`'s owner. When this process is not root (a test,
/// an agent of one's own), or the folder is root's, as it is.
pub fn run<T: Send>(data: &Path, f: impl FnOnce() -> T + Send) -> std::io::Result<T> {
    let (uid, gid) = owner(data)?;
    // SAFETY: geteuid only reads.
    if unsafe { libc::geteuid() } != 0 || uid == 0 {
        return Ok(f());
    }
    std::thread::scope(|s| {
        s.spawn(move || {
            // The raw system calls: glibc's setgroups would change every thread's groups; the
            // thread ends after `f`, so nothing is set back.
            // SAFETY: plain system calls with numbers; they change this thread only.
            let ok = unsafe {
                libc::syscall(libc::SYS_setgroups, 0usize, std::ptr::null::<libc::gid_t>()) == 0 && {
                    libc::setfsgid(gid);
                    libc::setfsuid(uid);
                    // an identity that cannot be set says nothing: asked again with one that never can
                    libc::setfsuid(u32::MAX) as u32 == uid && libc::setfsgid(u32::MAX) as u32 == gid
                }
            };
            if !ok {
                return Err(std::io::Error::other("the folder owner's rights could not be taken on"));
            }
            Ok(f())
        })
        .join()
        .unwrap_or_else(|_| Err(std::io::Error::other("the work in the folder failed")))
    })
}

/// A file of the folder, read as its owner; at most 16 MiB, and only a plain file (a pipe put there
/// would hold the agent up for ever).
pub fn read(data: &Path, file: &Path) -> std::io::Result<Vec<u8>> {
    run(data, || {
        use std::{io::Read, os::unix::fs::OpenOptionsExt};
        let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(file)?;
        if !f.metadata()?.is_file() {
            return Err(std::io::Error::other("not a plain file"));
        }
        let mut v = Vec::new();
        f.take(16 << 20).read_to_end(&mut v)?;
        Ok(v)
    })?
}

/// A file of the folder written whole, as its owner: beside it, then renamed over it.
pub fn write(data: &Path, file: &Path, body: &[u8]) -> std::io::Result<()> {
    run(data, || {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let name = file.file_name().and_then(|n| n.to_str()).ok_or_else(|| std::io::Error::other("no name"))?;
        let tmp = file.with_file_name(format!(".{name}.tmp"));
        let _ = std::fs::remove_file(&tmp);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o644).open(&tmp)?;
        f.write_all(body)?;
        std::fs::rename(&tmp, file)
    })?
}

/// A file of the folder taken away, as its owner.
pub fn remove(data: &Path, file: &Path) -> std::io::Result<()> {
    run(data, || std::fs::remove_file(file))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    /// As root, with a folder of `nobody`'s: what its owner may not do, the work there may not.
    #[test]
    fn work_in_somebody_elses_folder() {
        if unsafe { libc::geteuid() } != 0 {
            return;
        }
        let t = TempDir::new("asowner");
        let (data, secret) = (t.path().join("data"), t.path().join("secret"));
        std::fs::set_permissions(t.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir(&data).unwrap();
        std::fs::write(&secret, "root's").unwrap();
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::chown(&data, Some(65534), Some(65534)).unwrap();

        // written as the owner's
        let f = data.join("status.json");
        write(&data, &f, b"{}").unwrap();
        assert_eq!((std::fs::metadata(&f).unwrap().uid(), std::fs::metadata(&f).unwrap().gid()), (65534, 65534));
        assert_eq!(read(&data, &f).unwrap(), b"{}");

        // a link planted where it writes: replaced, not followed; what it pointed to untouched
        symlink(&secret, data.join(".status.json.tmp")).unwrap();
        write(&data, &f, b"new").unwrap();
        assert_eq!(std::fs::read(&secret).unwrap(), b"root's");
        assert_eq!(std::fs::metadata(&secret).unwrap().uid(), 0);
        // the file itself a link: the link is replaced
        std::fs::remove_file(&f).unwrap();
        symlink(&secret, &f).unwrap();
        assert!(read(&data, &f).is_err(), "a link is not read through");
        write(&data, &f, b"again").unwrap();
        assert!(!std::fs::symlink_metadata(&f).unwrap().is_symlink());
        assert_eq!(std::fs::read(&secret).unwrap(), b"root's");

        // work of its own: neither root's files, nor a folder root alone may write in
        assert!(run(&data, || std::fs::read(&secret)).unwrap().is_err());
        assert!(run(&data, || std::fs::write(t.path().join("x"), "x")).unwrap().is_err());
        // and this thread is root as before
        assert_eq!(std::fs::read(&secret).unwrap(), b"root's");
    }
}
