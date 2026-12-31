use fatfs::{Error, IoBase, Read, Seek, SeekFrom, Write};

pub struct RamDisk {
    size_in_bytes: usize,
    ptr: *mut u8,
    cur_pos: usize,
}

impl RamDisk {
    pub fn with_addr_and_size(addr: *mut u8, size: u64) -> Self {
        Self {
            size_in_bytes: usize::try_from(size).expect("ramdisk size does not fit usize"),
            ptr: addr,
            cur_pos: 0,
        }
    }
}

unsafe impl Send for RamDisk {}

impl IoBase for RamDisk {
    type Error = Error<()>;
}

impl Read for RamDisk {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        let capacity = self.size_in_bytes;
        let will_read = buf.len().min(512);
        let Some(end) = self.cur_pos.checked_add(will_read) else {
            return Err(Error::Io(()));
        };
        if end > capacity {
            return Err(Error::Io(()));
        }
        unsafe {
            core::ptr::copy(self.ptr.add(self.cur_pos), buf.as_mut_ptr(), will_read);
        }
        self.cur_pos = end;
        Ok(will_read)
    }
}

impl Write for RamDisk {
    fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        let will_write = if buf.len() < 512 { buf.len() } else { 512 };
        if self.cur_pos <= self.size_in_bytes && will_write <= self.size_in_bytes - self.cur_pos {
            unsafe {
                core::ptr::copy(buf.as_ptr(), self.ptr.add(self.cur_pos), will_write);
            }
            self.cur_pos += will_write;
            Ok(will_write)
        } else {
            Err(Error::Io(()))
        }
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl Seek for RamDisk {
    fn seek(&mut self, frm: SeekFrom) -> Result<u64, Self::Error> {
        let new_pos = match frm {
            SeekFrom::Start(offset) => offset as i64,
            SeekFrom::End(offset) => self.size_in_bytes as i64 + offset,
            SeekFrom::Current(offset) => self.cur_pos as i64 + offset,
        };
        if new_pos < 0 || new_pos > self.size_in_bytes as i64 {
            Err(Error::Io(()))
        } else {
            self.cur_pos = new_pos as usize;
            Ok(self.cur_pos as u64)
        }
    }
}

impl crate::vfs::VfsFile for RamDisk {
    fn size(&mut self) -> usize {
        self.size_in_bytes
    }

    fn read(&mut self, buf: &mut [u8]) -> usize {
        <Self as fatfs::Read>::read(self, buf).unwrap()
    }

    fn write(&mut self, buf: &[u8]) -> usize {
        <Self as fatfs::Write>::write(self, buf).unwrap()
    }

    fn seek(&mut self, pos: crate::vfs::SeekFrom) -> usize {
        <Self as fatfs::Seek>::seek(
            self,
            match pos {
                crate::vfs::SeekFrom::End(x) => fatfs::SeekFrom::End(x as i64),
                crate::vfs::SeekFrom::Current(x) => fatfs::SeekFrom::Current(x as i64),
                crate::vfs::SeekFrom::Start(x) => fatfs::SeekFrom::Start(x as u64),
            },
        )
        .unwrap() as usize
    }
}
