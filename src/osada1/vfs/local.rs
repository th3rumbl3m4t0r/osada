use std::{
    collections::HashSet,
    ffi::OsString,
    io,
    os::fd::AsRawFd,
    path::PathBuf,
    time::UNIX_EPOCH,
};

use async_trait::async_trait;
use futures_util::StreamExt;
use tokio::{fs, io::AsyncWriteExt};

use super::{Backend, ByteStream, Entry, FsError, ReadSeek, RelPath, Space};
use crate::beneath::{self, Details, Dir, Kind};

/// While a file comes in, what has come is put on the disk every this many bytes, in the background as the
/// rest goes on coming. A disk that takes writes into a cache of its own (a virtual one, a controller's) puts
/// them out for real only when asked: one sync at the end waited for all of them, gigabytes, with the sender
/// idle and the upload at 100%; and many at once wrote far below the disk's speed.
const SYNC_EVERY: u64 = 64 << 20;

/// A folder on this host. Nothing in it leads out of it (Round 66, crate::beneath): people cannot
/// make symlinks, but a site's container with a folder of theirs can. The folders the admin named
/// in `OSADA_LINKS_TO` are followed (that is how a media folder can be put into someone's home).
#[derive(Clone)]
pub struct Local {
    root: PathBuf,
    tmp: PathBuf,
}

fn rel(p: &RelPath) -> PathBuf {
    p.segs().iter().collect()
}

impl Local {
    /// `tmp` should be on the same filesystem as `root` so a finished upload is a rename.
    pub fn new(root: PathBuf, tmp: PathBuf) -> Self {
        Local { root, tmp }
    }

    /// Something done with the folder on a thread that may wait.
    async fn on<T: Send + 'static>(&self, f: impl FnOnce(&Local) -> Result<T, FsError> + Send + 'static) -> Result<T, FsError> {
        let me = self.clone();
        tokio::task::spawn_blocking(move || f(&me)).await.map_err(|e| FsError::Io(e.to_string()))?
    }

    /// The folder `p` is in, and its name there.
    fn parent(&self, p: &RelPath) -> Result<(Dir, OsString), FsError> {
        let (Some(d), Some(n)) = (p.parent(), p.name()) else { return Err(FsError::Invalid("not the root".into())) };
        Ok((beneath::dir(&self.root, &rel(&d))?, n.into()))
    }

    fn look(&self, p: &RelPath) -> Result<Details, FsError> {
        let d = Details::of(&beneath::look(&self.root, &rel(p))?.metadata()?);
        if matches!(d.kind, Kind::Link | Kind::Other) { Err(FsError::NotFound) } else { Ok(d) }
    }

    /// What is in `p`; a link counts as what it leads to, and is left out when that is nothing or
    /// not in here. Pipes and devices are left out too.
    fn entries(&self, p: &RelPath) -> Result<Vec<(String, Details)>, FsError> {
        let d = beneath::dir(&self.root, &rel(p))?;
        let mut out = Vec::new();
        for n in d.names()? {
            // (gone meanwhile)
            let Ok(mut x) = d.details(&n) else { continue };
            let Ok(name) = n.into_string() else { continue };
            if x.kind == Kind::Link {
                match p.child(&name).and_then(|c| self.look(&c)) {
                    Ok(t) => x = t,
                    Err(_) => continue,
                }
            }
            if x.kind != Kind::Other {
                out.push((name, x));
            }
        }
        Ok(out)
    }
}

fn entry(name: String, d: &Details) -> Entry {
    let dir = d.kind == Kind::Dir;
    Entry { name, is_dir: dir, size: if dir { 0 } else { d.size }, mtime: d.mtime.max(0), nanos: d.nanos }
}

#[async_trait]
impl Backend for Local {
    async fn stat(&self, p: &RelPath) -> Result<Entry, FsError> {
        let p = p.clone();
        self.on(move |l| Ok(entry(p.name().unwrap_or("").to_string(), &l.look(&p)?))).await
    }

    async fn list(&self, p: &RelPath) -> Result<Vec<Entry>, FsError> {
        let p = p.clone();
        self.on(move |l| Ok(l.entries(&p)?.into_iter().map(|(n, d)| entry(n, &d)).collect())).await
    }

    async fn open(&self, p: &RelPath) -> Result<(Entry, Box<dyn ReadSeek>), FsError> {
        let p = p.clone();
        let (e, f) = self
            .on(move |l| {
                let f = beneath::open(&l.root, &rel(&p))?;
                Ok((entry(p.name().unwrap_or("").to_string(), &Details::of(&f.metadata()?)), f))
            })
            .await?;
        Ok((e, Box::new(fs::File::from_std(f))))
    }

    async fn write(&self, p: &RelPath, mut data: ByteStream) -> Result<Entry, FsError> {
        if p.is_root() {
            return Err(FsError::Invalid("cannot write the root".into()));
        }
        let q = p.clone();
        self.on(move |l| {
            l.parent(&q)?;
            match l.look(&q) {
                Ok(d) if d.kind == Kind::Dir => Err(FsError::IsDir),
                _ => Ok(()),
            }
        })
        .await?;
        let tmp = self.tmp.join(format!("up-{}", crate::osada1::crypto::random_token(12)));
        let res: Result<(), FsError> = async {
            let mut f = fs::File::create(&tmp).await?;
            let (mut since, mut syncing) = (0u64, None::<tokio::task::JoinHandle<io::Result<()>>>);
            while let Some(chunk) = data.next().await {
                let chunk = chunk?;
                f.write_all(&chunk).await?;
                since += chunk.len() as u64;
                if since >= SYNC_EVERY {
                    // the one before has to be done first: a disk slower than the sender slows the sender
                    if let Some(s) = syncing.take() {
                        s.await.map_err(io::Error::other)??;
                    }
                    f.flush().await?;
                    let g = f.try_clone().await?.into_std().await;
                    syncing = Some(tokio::task::spawn_blocking(move || g.sync_data()));
                    since = 0;
                }
            }
            if let Some(s) = syncing.take() {
                s.await.map_err(io::Error::other)??;
            }
            f.sync_all().await?;
            drop(f);
            let (q, t) = (p.clone(), tmp.clone());
            self.on(move |l| {
                let (d, n) = l.parent(&q)?;
                Ok(d.take(&t, &n)?)
            })
            .await
        }
        .await;
        if res.is_err() {
            let _ = fs::remove_file(&tmp).await;
        }
        res?;
        self.stat(p).await
    }

    async fn mkdir(&self, p: &RelPath) -> Result<(), FsError> {
        if p.is_root() {
            return Err(FsError::Exists);
        }
        let p = p.clone();
        self.on(move |l| {
            let (d, n) = l.parent(&p)?;
            Ok(d.mkdir(&n)?)
        })
        .await
    }

    async fn remove(&self, p: &RelPath) -> Result<(), FsError> {
        if p.is_root() {
            return Err(FsError::Invalid("cannot remove the root".into()));
        }
        let p = p.clone();
        self.on(move |l| {
            let (d, n) = l.parent(&p)?;
            Ok(d.remove(&n)?)
        })
        .await
    }

    async fn rename(&self, from: &RelPath, to: &RelPath) -> Result<(), FsError> {
        let (a, b) = (from.clone(), to.clone());
        self.on(move |l| {
            let ((d, n), (e, m)) = (l.parent(&a)?, l.parent(&b)?);
            Ok(d.rename(&n, &e, &m)?)
        })
        .await
    }

    async fn space(&self, p: &RelPath) -> Result<Option<Space>, FsError> {
        let p = p.clone();
        self.on(move |l| Ok(Some(statvfs(&beneath::look(&l.root, &rel(&p))?)?))).await
    }

    async fn set_mtime(&self, p: &RelPath, mtime: i64) -> Result<(), FsError> {
        let (p, t) = (p.clone(), UNIX_EPOCH + std::time::Duration::from_secs(mtime.max(0) as u64));
        self.on(move |l| Ok(beneath::open(&l.root, &rel(&p))?.set_modified(t)?)).await
    }

    async fn du(&self, p: &RelPath) -> Result<u64, FsError> {
        let p = p.clone();
        self.on(move |l| l.du_in(&p)).await
    }
}

impl Local {
    /// Bytes in the files under `top`, symlinks followed as `list` does; each
    /// folder is walked once, so a link loop ends.
    fn du_in(&self, top: &RelPath) -> Result<u64, FsError> {
        let m = self.look(top)?;
        let mut seen = HashSet::from([(m.dev, m.ino)]);
        let mut todo = vec![top.clone()];
        let mut n = 0;
        while let Some(d) = todo.pop() {
            let list = match self.entries(&d) {
                Ok(l) => l,
                Err(e) if d == *top => return Err(e),
                Err(_) => continue,
            };
            for (name, x) in list {
                if x.kind != Kind::Dir {
                    n += x.size;
                } else if seen.insert((x.dev, x.ino)) {
                    todo.extend(d.child(&name));
                }
            }
        }
        Ok(n)
    }
}

fn statvfs(f: &std::fs::File) -> io::Result<Space> {
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatvfs(f.as_raw_fd(), &mut s) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let f = s.f_frsize as u64;
    Ok(Space {
        size: s.f_blocks as u64 * f,
        used: s.f_blocks.saturating_sub(s.f_bfree) as u64 * f,
        free: s.f_bavail as u64 * f,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn once(b: &'static [u8]) -> ByteStream {
        Box::pin(futures_util::stream::once(async move { Ok(bytes::Bytes::from_static(b)) }))
    }

    /// A link a site's container left in someone's folder (Round 66).
    #[tokio::test]
    async fn links_do_not_lead_out() {
        let d = std::env::temp_dir().join(format!("osada-local-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for p in ["users/anna/Music", "tmp", "users/jan"] {
            std::fs::create_dir_all(d.join(p)).unwrap();
        }
        std::fs::write(d.join("osada.db"), "hashes").unwrap();
        std::fs::write(d.join("users/jan/diary"), "his").unwrap();
        let m = d.join("users/anna/Music");
        std::os::unix::fs::symlink(d.join("osada.db"), m.join("db")).unwrap();
        std::os::unix::fs::symlink("../../jan", m.join("jan")).unwrap();
        std::fs::write(m.join("song"), "la").unwrap();
        let l = Local::new(d.join("users/anna"), d.join("tmp"));
        let p = |s: &str| RelPath::parse(s).unwrap();
        let names: Vec<String> = l.list(&p("Music")).await.unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["song"]);
        for x in ["Music/db", "Music/jan", "Music/jan/diary"] {
            assert!(matches!(l.stat(&p(x)).await, Err(FsError::NotFound)), "{x}");
            assert!(l.open(&p(x)).await.is_err(), "{x}");
            assert!(l.set_mtime(&p(x), 5).await.is_err(), "{x}");
        }
        assert!(l.write(&p("Music/jan/new"), once(b"x")).await.is_err());
        assert!(l.remove(&p("Music/jan/diary")).await.is_err());
        assert!(l.rename(&p("Music/jan/diary"), &p("mine")).await.is_err());
        assert!(l.mkdir(&p("Music/jan/dir")).await.is_err());
        assert_eq!(l.du(&p("")).await.unwrap(), 2);
        // writing over the link writes a file, not what it led to
        assert_eq!(l.write(&p("Music/db"), once(b"mine")).await.unwrap().size, 4);
        assert_eq!(std::fs::read(d.join("osada.db")).unwrap(), b"hashes");
        // and as ever
        l.mkdir(&p("a")).await.unwrap();
        assert!(matches!(l.mkdir(&p("a")).await, Err(FsError::Exists)));
        l.rename(&p("Music/song"), &p("a/song")).await.unwrap();
        assert!(matches!(l.rename(&p("Music/db"), &p("a/song")).await, Err(FsError::Exists)));
        assert!(matches!(l.open(&p("a")).await, Err(FsError::IsDir)));
        assert!(matches!(l.write(&p("a"), once(b"")).await, Err(FsError::IsDir)));
        assert!(matches!(l.write(&p("none/x"), once(b"")).await, Err(FsError::NotFound)));
        l.set_mtime(&p("a/song"), 1000).await.unwrap();
        assert_eq!(l.stat(&p("a/song")).await.unwrap().mtime, 1000);
        assert!(l.space(&p("a")).await.unwrap().unwrap().size > 0);
        l.remove(&p("a")).await.unwrap();
        l.remove(&p("Music/jan")).await.unwrap();
        assert!(d.join("users/jan/diary").exists() && l.stat(&p("a")).await.is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
