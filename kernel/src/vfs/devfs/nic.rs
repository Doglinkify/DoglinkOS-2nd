use alloc::sync::Arc;
use spin::Mutex;

use crate::vfs::VfsFile;

struct NicDevice {
    idx: usize,
}

impl NicDevice {
    pub fn new(idx: usize) -> Result<Self, ()> {
        #[cfg(target_arch = "x86_64")]
        if idx < crate::net::NICS.lock().len() {
            return Ok(Self { idx });
        }

        // Keep the devfs interface available on platforms whose NIC backend is
        // not implemented yet, without exposing a device that cannot operate.
        #[cfg(not(target_arch = "x86_64"))]
        let _ = idx;
        Err(())
    }
}

impl VfsFile for NicDevice {
    fn size(&mut self) -> usize {
        0
    }

    fn read(&mut self, buf: &mut [u8]) -> usize {
        #[cfg(target_arch = "x86_64")]
        if let Some(frame) = crate::net::NICS.lock()[self.idx].pop_frame().ok() {
            let count = frame.len().min(buf.len());
            buf[..count].copy_from_slice(&frame[..count]);
            return count;
        }
        let _ = buf;
        0
    }

    fn write(&mut self, buf: &[u8]) -> usize {
        let _ = buf;
        0
    }

    fn seek(&mut self, _pos: crate::vfs::SeekFrom) -> usize {
        0
    }
}

pub(super) fn open(path: &str) -> Result<Arc<Mutex<dyn VfsFile>>, ()> {
    let Some(number) = path.strip_prefix("/nic") else {
        return Err(());
    };

    let Ok(idx) = number.parse() else {
        return Err(());
    };

    Ok(Arc::new(Mutex::new(NicDevice::new(idx)?)))
}
