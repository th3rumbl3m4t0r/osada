//! Files under a folder others can write into, opened so that nothing leads out of it (Round 66).
//!
//! osada's people cannot make symlinks, but a site's container that has a folder of theirs to write
//! to (Round 18) can: `Music/x -> /home/osada/shelf.db` would have been read, or written, by the
//! service as if it were the person's. So what is opened here stays beneath its root: links inside
//! it are followed, links out of it are not there, but for the folders the admin named in
//! `OSADA_LINKS_TO` (colon-separated; how a media folder is put into someone's home).
//!
//! On Linux the kernel does it (openat2, RESOLVE_BENEATH), so there is no moment between looking and
//! opening; elsewhere, and on kernels before 5.6, the path is walked a name at a time and no link is
//! followed at all.

use std::{
    ffi::{CStr, CString, OsStr},
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Path, PathBuf},
    sync::OnceLock,
};

fn cstr(s: &OsStr) -> io::Result<CString> {
    CString::new(s.as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

fn fd(r: libc::c_int) -> io::Result<OwnedFd> {
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a descriptor the kernel just gave to this function alone
    Ok(unsafe { OwnedFd::from_raw_fd(r) })
}

/// To look at only (its details, or a name in it).
#[cfg(target_os = "linux")]
const LOOK: libc::c_int = libc::O_PATH;
#[cfg(not(target_os = "linux"))]
const LOOK: libc::c_int = libc::O_RDONLY | libc::O_NONBLOCK;

/// The folders links out of a root may lead to: `OSADA_LINKS_TO`.
fn allowed() -> &'static [PathBuf] {
    static A: OnceLock<Vec<PathBuf>> = OnceLock::new();
    A.get_or_init(|| {
        let v = std::env::var_os("OSADA_LINKS_TO").unwrap_or_default();
        std::env::split_paths(&v).filter(|p| p.is_absolute() && p.parent().is_some()).filter_map(|p| std::fs::canonicalize(p).ok()).collect()
    })
}

/// A name at a time, no links at all.
fn walk(root: OwnedFd, rel: &Path, flags: libc::c_int) -> io::Result<OwnedFd> {
    let names: Vec<_> = rel.components().collect();
    let mut at = root;
    for (i, c) in names.iter().enumerate() {
        let std::path::Component::Normal(n) = c else { return Err(io::Error::from(io::ErrorKind::InvalidInput)) };
        let f = if i + 1 == names.len() { flags } else { LOOK | libc::O_DIRECTORY };
        // SAFETY: a valid descriptor and a string that ends with a zero
        at = fd(unsafe { libc::openat(at.as_raw_fd(), cstr(n)?.as_ptr(), f | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0) })?;
    }
    Ok(at)
}

#[cfg(target_os = "linux")]
fn in_kernel(root: &OwnedFd, rel: &Path, flags: libc::c_int, links: bool) -> io::Result<OwnedFd> {
    let rel = cstr(rel.as_os_str())?;
    // SAFETY: open_how is plain numbers
    let mut how: libc::open_how = unsafe { std::mem::zeroed() };
    how.flags = (flags | libc::O_CLOEXEC) as u64;
    how.resolve = libc::RESOLVE_BENEATH | libc::RESOLVE_NO_MAGICLINKS | if links { 0 } else { libc::RESOLVE_NO_SYMLINKS };
    let mut tries = 0;
    loop {
        // SAFETY: the pointers live through the call, the size is the struct's
        let r = unsafe { libc::syscall(libc::SYS_openat2, root.as_raw_fd(), rel.as_ptr(), &how, std::mem::size_of::<libc::open_how>()) };
        match fd(r as libc::c_int) {
            // something was renamed meanwhile
            Err(e) if e.raw_os_error() == Some(libc::EAGAIN) && tries < 64 => tries += 1,
            r => return r,
        }
    }
}

fn root_fd(root: &Path) -> io::Result<OwnedFd> {
    // SAFETY: a string that ends with a zero. (The root is osada's own: it may be a link itself.)
    fd(unsafe { libc::open(cstr(root.as_os_str())?.as_ptr(), LOOK | libc::O_DIRECTORY | libc::O_CLOEXEC) })
}

fn no_way_out() -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, "a link that leads out of its folder")
}

/// `rel` (no `..`) beneath `root`, opened with `flags`.
fn open_with(root: &Path, rel: &Path, flags: libc::c_int) -> io::Result<OwnedFd> {
    let base = root_fd(root)?;
    let rel = if rel.as_os_str().is_empty() { Path::new(".") } else { rel };
    #[cfg(target_os = "linux")]
    let first = match in_kernel(&base, rel, flags, true) {
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) => walk_or_self(base, rel, flags),
        r => r,
    };
    #[cfg(not(target_os = "linux"))]
    let first = walk_or_self(base, rel, flags);
    match first {
        // a link by its whole path, or one that leads out: where to?
        Err(e) if matches!(e.raw_os_error(), Some(libc::EXDEV | libc::ELOOP | libc::ENOTDIR | libc::EMLINK)) => {
            if e.raw_os_error() == Some(libc::ENOTDIR) && cfg!(target_os = "linux") {
                return Err(e);
            }
            let real = std::fs::canonicalize(root.join(rel))?;
            let own = std::fs::canonicalize(root)?;
            for top in std::iter::once(&own).chain(allowed()) {
                let Ok(rest) = real.strip_prefix(top) else { continue };
                let base = root_fd(top)?;
                let rest = if rest.as_os_str().is_empty() { Path::new(".") } else { rest };
                #[cfg(target_os = "linux")]
                match in_kernel(&base, rest, flags, false) {
                    Err(e) if matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) => {}
                    r => return r,
                }
                return walk_or_self(base, rest, flags);
            }
            Err(no_way_out())
        }
        r => r,
    }
}

fn walk_or_self(base: OwnedFd, rel: &Path, flags: libc::c_int) -> io::Result<OwnedFd> {
    if rel == Path::new(".") {
        // SAFETY: a valid descriptor and a string that ends with a zero
        return fd(unsafe { libc::openat(base.as_raw_fd(), c".".as_ptr(), flags | libc::O_CLOEXEC, 0) });
    }
    walk(base, rel, flags)
}

/// To look at: its details (`metadata`) only.
pub fn look(root: &Path, rel: &Path) -> io::Result<File> {
    Ok(File::from(open_with(root, rel, LOOK)?))
}

const READ: libc::c_int = libc::O_RDONLY | libc::O_NONBLOCK | libc::O_NOCTTY;

/// A file to read. Only a real one: a pipe would be waited for, a device do who knows what.
pub fn open(root: &Path, rel: &Path) -> io::Result<File> {
    a_file(File::from(open_with(root, rel, READ)?))
}

/// The same with no links on the way at all (what a walk that skips them found).
pub fn open_plain(root: &Path, rel: &Path) -> io::Result<File> {
    let base = root_fd(root)?;
    #[cfg(target_os = "linux")]
    let f = match in_kernel(&base, rel, READ, false) {
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EPERM)) => walk(base, rel, READ),
        r => r,
    };
    #[cfg(not(target_os = "linux"))]
    let f = walk(base, rel, READ);
    a_file(File::from(f?))
}

fn a_file(f: File) -> io::Result<File> {
    let m = f.metadata()?;
    if m.is_dir() {
        return Err(io::Error::from(io::ErrorKind::IsADirectory));
    }
    if !m.is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "not a file"));
    }
    Ok(f)
}

/// The same, whole.
pub fn read(root: &Path, rel: &Path) -> io::Result<Vec<u8>> {
    let mut v = Vec::new();
    io::Read::read_to_end(&mut open(root, rel)?, &mut v)?;
    Ok(v)
}

/// What a name in a folder is (`name` itself, a link as a link).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Details {
    pub kind: Kind,
    pub size: u64,
    pub mtime: i64,
    pub nanos: u32,
    pub dev: u64,
    pub ino: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    Link,
    /// Pipes, sockets, devices.
    Other,
}

impl Details {
    pub fn of(m: &std::fs::Metadata) -> Details {
        use std::os::unix::fs::MetadataExt;
        let t = m.file_type();
        let kind = if t.is_dir() {
            Kind::Dir
        } else if t.is_file() {
            Kind::File
        } else if t.is_symlink() {
            Kind::Link
        } else {
            Kind::Other
        };
        Details { kind, size: m.len(), mtime: m.mtime(), nanos: m.mtime_nsec() as u32, dev: m.dev(), ino: m.ino() }
    }
}

/// A folder beneath a root, to do things by name in: what the name is a link to is never touched.
pub struct Dir(OwnedFd);

pub fn dir(root: &Path, rel: &Path) -> io::Result<Dir> {
    Ok(Dir(open_with(root, rel, libc::O_RDONLY | libc::O_DIRECTORY)?))
}

fn done(r: libc::c_int) -> io::Result<()> {
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

impl Dir {
    /// The names in it.
    pub fn names(&self) -> io::Result<Vec<std::ffi::OsString>> {
        // SAFETY: a descriptor of its own for the stream, which closedir closes; readdir's entry is
        // read before the next call
        unsafe {
            let own = libc::openat(self.0.as_raw_fd(), c".".as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC);
            if own < 0 {
                return Err(io::Error::last_os_error());
            }
            let d = libc::fdopendir(own);
            if d.is_null() {
                let e = io::Error::last_os_error();
                libc::close(own);
                return Err(e);
            }
            let mut out = Vec::new();
            loop {
                let e = libc::readdir(d);
                if e.is_null() {
                    break;
                }
                let n = CStr::from_ptr((*e).d_name.as_ptr()).to_bytes();
                if n != b"." && n != b".." {
                    out.push(OsStr::from_bytes(n).to_os_string());
                }
            }
            libc::closedir(d);
            Ok(out)
        }
    }

    pub fn details(&self, name: &OsStr) -> io::Result<Details> {
        let n = cstr(name)?;
        // SAFETY: a zeroed stat is valid, the pointers live through the call
        let mut s: libc::stat = unsafe { std::mem::zeroed() };
        done(unsafe { libc::fstatat(self.0.as_raw_fd(), n.as_ptr(), &mut s, libc::AT_SYMLINK_NOFOLLOW) })?;
        let kind = match s.st_mode & libc::S_IFMT {
            libc::S_IFDIR => Kind::Dir,
            libc::S_IFREG => Kind::File,
            libc::S_IFLNK => Kind::Link,
            _ => Kind::Other,
        };
        #[allow(clippy::unnecessary_cast)]
        Ok(Details { kind, size: s.st_size as u64, mtime: s.st_mtime as i64, nanos: s.st_mtime_nsec as u32, dev: s.st_dev as u64, ino: s.st_ino as u64 })
    }

    pub fn mkdir(&self, name: &OsStr) -> io::Result<()> {
        // SAFETY: as above
        done(unsafe { libc::mkdirat(self.0.as_raw_fd(), cstr(name)?.as_ptr(), 0o777) })
    }

    /// `from` (a path of osada's own) becomes `name` here, over what file is there.
    pub fn take(&self, from: &Path, name: &OsStr) -> io::Result<()> {
        // SAFETY: as above
        let r = done(unsafe { libc::renameat(libc::AT_FDCWD, cstr(from.as_os_str())?.as_ptr(), self.0.as_raw_fd(), cstr(name)?.as_ptr()) });
        match r {
            // another filesystem (a home of its own): copied next to it, then renamed
            Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
                let part = format!(".{}.osada-part", rand::random::<u64>());
                let c = cstr(OsStr::new(&part))?;
                let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
                // SAFETY: as above
                let mut to = File::from(fd(unsafe { libc::openat(self.0.as_raw_fd(), c.as_ptr(), flags, 0o666) })?);
                let r = (|| {
                    io::copy(&mut File::open(from)?, &mut to)?;
                    to.sync_all()?;
                    // SAFETY: as above
                    done(unsafe { libc::renameat(self.0.as_raw_fd(), c.as_ptr(), self.0.as_raw_fd(), cstr(name)?.as_ptr()) })
                })();
                if r.is_err() {
                    // SAFETY: as above
                    unsafe { libc::unlinkat(self.0.as_raw_fd(), c.as_ptr(), 0) };
                } else {
                    let _ = std::fs::remove_file(from);
                }
                r
            }
            r => r,
        }
    }

    /// `name` here becomes `as_name` in `to`, where nothing may be yet.
    pub fn rename(&self, name: &OsStr, to: &Dir, as_name: &OsStr) -> io::Result<()> {
        let (a, b) = (cstr(name)?, cstr(as_name)?);
        #[cfg(target_os = "linux")]
        {
            // SAFETY: as above
            let r = done(unsafe { libc::renameat2(self.0.as_raw_fd(), a.as_ptr(), to.0.as_raw_fd(), b.as_ptr(), libc::RENAME_NOREPLACE) });
            // (a filesystem that cannot: as elsewhere)
            if !r.as_ref().is_err_and(|e| matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS))) {
                return r;
            }
        }
        if to.details(as_name).is_ok() {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        // SAFETY: as above
        done(unsafe { libc::renameat(self.0.as_raw_fd(), a.as_ptr(), to.0.as_raw_fd(), b.as_ptr()) })
    }

    /// `name` and, when it is a folder, everything in it; a link itself only.
    pub fn remove(&self, name: &OsStr) -> io::Result<()> {
        if self.details(name)?.kind != Kind::Dir {
            // SAFETY: as above
            return done(unsafe { libc::unlinkat(self.0.as_raw_fd(), cstr(name)?.as_ptr(), 0) });
        }
        // the standard library's goes by descriptors too, from the folder on
        #[cfg(target_os = "linux")]
        return std::fs::remove_dir_all(Path::new(&format!("/proc/self/fd/{}", self.0.as_raw_fd())).join(name));
        #[cfg(not(target_os = "linux"))]
        {
            // SAFETY: as above
            let d = Dir(fd(unsafe { libc::openat(self.0.as_raw_fd(), cstr(name)?.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) })?);
            for n in d.names()? {
                d.remove(&n)?;
            }
            // SAFETY: as above
            done(unsafe { libc::unlinkat(self.0.as_raw_fd(), cstr(name)?.as_ptr(), libc::AT_REMOVEDIR) })
        }
    }

    pub fn as_raw(&self) -> libc::c_int {
        self.0.as_raw_fd()
    }
}

/// Where an open file really is.
pub fn real(f: &impl AsRawFd, path: &Path) -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Ok(p) = std::fs::read_link(format!("/proc/self/fd/{}", f.as_raw_fd())) {
        return Ok(p);
    }
    let _ = f;
    std::fs::canonicalize(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn nothing_leads_out() {
        let d = std::env::temp_dir().join(format!("osada-beneath-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (home, out) = (d.join("users/anna"), d.join("secret"));
        std::fs::create_dir_all(home.join("a/b")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("db"), "passwords").unwrap();
        std::fs::write(home.join("a/b/f"), "mine").unwrap();
        symlink(out.join("db"), home.join("db")).unwrap();
        symlink("../../secret/db", home.join("db2")).unwrap();
        symlink(&out, home.join("dir")).unwrap();
        symlink("a/b", home.join("in")).unwrap();
        symlink(home.join("a/b/f"), home.join("whole")).unwrap();
        symlink("/proc/self/environ", home.join("env")).unwrap();
        symlink("loop", home.join("loop")).unwrap();
        for p in ["db", "db2", "dir/db", "env", "loop", "in/../../../secret/db"] {
            assert!(read(&home, Path::new(p)).is_err(), "{p}");
            assert!(look(&home, Path::new(p)).is_err(), "{p}");
            assert!(open_plain(&home, Path::new(p)).is_err(), "{p}");
        }
        assert!(dir(&home, Path::new("dir")).is_err());
        assert_eq!(read(&home, Path::new("a/b/f")).unwrap(), b"mine");
        #[cfg(target_os = "linux")]
        {
            assert_eq!(read(&home, Path::new("in/f")).unwrap(), b"mine", "a link inside");
            assert_eq!(read(&home, Path::new("whole")).unwrap(), b"mine", "a link inside, by its whole path");
        }
        assert!(open_plain(&home, Path::new("in/f")).is_err() && open_plain(&home, Path::new("a/b/f")).is_ok());
        assert!(look(&home, Path::new("")).unwrap().metadata().unwrap().is_dir());
        assert_eq!(read(&home, Path::new("a")).unwrap_err().kind(), io::ErrorKind::IsADirectory);
        assert_eq!(read(&home, Path::new("none")).unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(read(&home, Path::new("a/b/f/x")).unwrap_err().kind(), io::ErrorKind::NotADirectory);
        // a pipe is not waited for
        let c = cstr(home.join("pipe").as_os_str()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert!(open(&home, Path::new("pipe")).is_err());
        // by name in a folder: the link, not what it leads to
        let top = dir(&home, Path::new("")).unwrap();
        assert_eq!(top.details(OsStr::new("db")).unwrap().kind, Kind::Link);
        std::fs::write(d.join("up"), "new").unwrap();
        top.take(&d.join("up"), OsStr::new("db")).unwrap();
        assert_eq!(std::fs::read(out.join("db")).unwrap(), b"passwords");
        assert_eq!(read(&home, Path::new("db")).unwrap(), b"new");
        top.remove(OsStr::new("dir")).unwrap();
        assert!(out.join("db").exists());
        symlink(&out, home.join("a/b/dir")).unwrap();
        top.remove(OsStr::new("a")).unwrap();
        assert!(out.join("db").exists() && !home.join("a").exists());
        top.mkdir(OsStr::new("n")).unwrap();
        assert_eq!(top.rename(OsStr::new("n"), &top, OsStr::new("db")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        top.rename(OsStr::new("n"), &top, OsStr::new("m")).unwrap();
        assert!(top.names().unwrap().contains(&"m".into()));
        let _ = std::fs::remove_dir_all(&d);
    }
}
