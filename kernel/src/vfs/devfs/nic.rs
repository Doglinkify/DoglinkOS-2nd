use alloc::sync::Arc;
use spin::Mutex;

use crate::vfs::VfsFile;

struct NicDevice {
    idx: usize,
}

impl NicDevice {
    pub fn new(idx: usize) -> Result<Self, ()> {
        let _ = idx;
        Err(())
    }
}

impl VfsFile for NicDevice {
    fn size(&mut self) -> usize {
        0
    }

    fn read(&mut self, buf: &mut [u8]) -> usize {
        let _ = (self.idx, buf);
        0
    }

    fn write(&mut self, _buf: &[u8]) -> usize {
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
