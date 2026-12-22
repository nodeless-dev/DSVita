use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const MAX_SIZE: usize = 0x800000;
const SIZES: [usize; 9] = [512, 8192, 32768, 65536, 131072, 262144, 524288, 1048576, MAX_SIZE];

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

// Vita newlib's rename removes the destination *before* sceIoRename.
// Keep the original under a separate name until the new file is in place.
#[cfg(any(target_os = "vita", test))]
fn recover(path: &Path) -> io::Result<()> {
    let backup = sibling(path, ".dsvita-bak");
    if !path.try_exists()? && backup.try_exists()? {
        fs::rename(backup, path)?;
    }
    Ok(())
}

#[cfg(any(target_os = "vita", test))]
fn replace_vita(tmp: &Path, path: &Path) -> io::Result<()> {
    recover(path)?;
    if !path.try_exists()? {
        return fs::rename(tmp, path);
    }
    let backup = sibling(path, ".dsvita-bak");
    // A previous successful install may have been interrupted before cleanup.
    if backup.try_exists()? {
        fs::remove_file(&backup)?;
    }
    fs::rename(path, &backup)?;
    if let Err(err) = fs::rename(tmp, path) {
        recover(path)?;
        return Err(err);
    }
    let _ = fs::remove_file(backup);
    Ok(())
}

fn write_temporary(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    let mut index = 0;
    let (tmp, mut file) = loop {
        let tmp = sibling(path, &format!(".dsvita-tmp{index}"));
        match File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(err) if err.kind() == ErrorKind::AlreadyExists && index < 32 => index += 1,
            Err(err) => return Err(err),
        }
    };
    let result = write(&mut file).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| {
        #[cfg(target_os = "vita")]
        return replace_vita(&tmp, path);
        #[cfg(not(target_os = "vita"))]
        fs::rename(&tmp, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn write_file(path: &Path, data: &[u8]) -> io::Result<()> {
    write_temporary(path, |file| file.write_all(data))
}

#[derive(Default)]
struct Buffer {
    data: Vec<u8>,
    dirty: bool,
}

pub struct SaveFile {
    path: PathBuf,
    buf: Mutex<Buffer>,
}

impl SaveFile {
    pub fn open(path: PathBuf, expected: usize) -> io::Result<(Self, u32)> {
        #[cfg(target_os = "vita")]
        recover(&path)?;
        let mut data = Vec::new();
        match File::open(&path) {
            Ok(mut file) => {
                let len = file.metadata()?.len();
                if len > MAX_SIZE as u64 {
                    return Err(io::Error::new(ErrorKind::InvalidData, "Save file too large"));
                }
                data.resize(len as usize, 0);
                file.read_exact(&mut data)?;
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        // Keep any padding from other emulators. Never silently truncate a save.
        let size = if SIZES.contains(&expected) { expected } else { data.len() };
        if size != 0 && !SIZES.contains(&size) {
            return Err(io::Error::new(ErrorKind::InvalidData, "Unknown save file size"));
        }
        data.resize(size.max(data.len()), 0xff);
        Ok((
            Self {
                path,
                buf: Mutex::new(Buffer { data, dirty: false }),
            },
            size as u32,
        ))
    }

    pub fn grow(&self, len: usize) {
        let mut buf = self.buf.lock().unwrap();
        if len > buf.data.len() {
            buf.data.resize(len, 0xff);
        }
    }

    pub fn read(&self, addr: u32) -> u8 {
        self.buf.lock().unwrap().data.get(addr as usize).copied().unwrap_or(0xff)
    }

    pub fn read_slice(&self, addr: u32, out: &mut [u8]) {
        let buf = self.buf.lock().unwrap();
        let data = buf.data.get(addr as usize..).unwrap_or_default();
        let n = data.len().min(out.len());
        out[..n].copy_from_slice(&data[..n]);
        out[n..].fill(0xff);
    }

    pub fn write(&self, size: u32, addr: u32, bytes: &[u8]) {
        let len = bytes.len().min(size.saturating_sub(addr) as usize);
        if len == 0 {
            return;
        }
        let mut buf = self.buf.lock().unwrap();
        buf.data[addr as usize..addr as usize + len].copy_from_slice(&bytes[..len]);
        buf.dirty = true;
    }

    // Only the save worker flushes. Writes concurrent with I/O mark the next
    // snapshot dirty. A failed write always re-arms the retry.
    pub fn flush(&self) -> io::Result<bool> {
        let snapshot = {
            let mut buf = self.buf.lock().unwrap();
            if !buf.dirty {
                return Ok(false);
            }
            let mut copy = Vec::new();
            copy.try_reserve_exact(buf.data.len()).map_err(|_| ErrorKind::OutOfMemory)?;
            copy.extend_from_slice(&buf.data);
            buf.dirty = false;
            copy
        };
        if let Err(err) = write_file(&self.path, &snapshot) {
            self.buf.lock().unwrap().dirty = true;
            return Err(err);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dsvita-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir.join("test.sav")
    }

    #[test]
    fn short_write_and_vita_rename_failure_preserve_previous_save() {
        let path = temp("rollback");
        fs::write(&path, b"old").unwrap();
        assert!(write_temporary(&path, |file| {
            file.write_all(b"partial")?;
            Err(ErrorKind::WriteZero.into())
        })
        .is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        let tmp = sibling(&path, ".missing");
        assert!(replace_vita(&tmp, &path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        fs::rename(&path, sibling(&path, ".dsvita-bak")).unwrap();
        recover(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"old");
        fs::write(&tmp, b"new").unwrap();
        replace_vita(&tmp, &path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn retry_after_io_error_and_clip_at_end() {
        let path = temp("retry");
        let (save, size) = SaveFile::open(path.clone(), 512).unwrap();
        save.write(size, u32::MAX, &[1]);
        assert!(!save.flush().unwrap());
        save.write(size, 511, &[3, 4]);
        fs::remove_dir(path.parent().unwrap()).unwrap();
        assert!(save.flush().is_err());
        fs::create_dir(path.parent().unwrap()).unwrap();
        assert!(save.flush().unwrap());
        assert!(!save.flush().unwrap());
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 512);
        assert_eq!(&bytes[510..], &[255, 3]);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn short_and_padded_saves() {
        let path = temp("sizes");
        fs::write(&path, [42; 4]).unwrap();
        assert!(SaveFile::open(path.clone(), 0).is_err());
        let (save, _) = SaveFile::open(path.clone(), 512).unwrap();
        assert_eq!((save.read(3), save.read(4)), (42, 255));
        fs::write(&path, [7; 8192]).unwrap();
        let (save, size) = SaveFile::open(path.clone(), 512).unwrap();
        save.write(size, 511, &[5, 6]);
        save.flush().unwrap();
        assert_eq!(&fs::read(&path).unwrap()[511..513], &[5, 7]);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
