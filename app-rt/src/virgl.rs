//! Client for the DoglinkOS VirGL device-file protocol.

#[path = "../../kernel/src/virtio_gpu/abi.rs"]
pub mod abi;

use core::arch::asm;

use crate::{sys_close, sys_getticks, sys_open, sys_read3};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Unavailable,
    TooLarge,
    Timeout,
    Protocol,
    Rejected(u16),
}

pub struct Device {
    fd: usize,
    magic: [u8; 4],
    tag: u32,
    usable: bool,
}

impl Device {
    pub fn open() -> Result<Self, Error> {
        Self::open_as(abi::DEVICE, abi::MAGIC)
    }

    pub(crate) fn open_as(path: &str, magic: [u8; 4]) -> Result<Self, Error> {
        let fd = sys_open(path, false).ok_or(Error::Unavailable)?;
        Ok(Self {
            fd,
            magic,
            tag: 0,
            usable: true,
        })
    }

    /// Complete one request, returning the number of bytes written to `result`.
    pub fn request(&mut self, op: u16, body: &[u8], result: &mut [u8]) -> Result<usize, Error> {
        if !self.usable {
            return Err(Error::Protocol);
        }
        if body.len() > abi::MAX_PAYLOAD {
            return Err(Error::TooLarge);
        }
        self.tag = self.tag.wrapping_add(1);
        let mut buf = [0; abi::MAX_PACKET];
        let mut header = [0; abi::HEADER];
        abi::Header {
            op,
            status: 0,
            tag: self.tag,
            len: body.len(),
        }
        .encode_as(self.magic, &mut header);
        let end = abi::HEADER + body.len();
        buf[..abi::HEADER].copy_from_slice(&header);
        buf[abi::HEADER..end].copy_from_slice(body);
        unsafe {
            asm!("int 0x80", in("rax") 1, in("rdi") self.fd, in("rsi") buf.as_ptr(), in("rcx") end);
        }
        if let Err(error) = self.read_exact(&mut header) {
            self.usable = false;
            return Err(error);
        }
        let Some(response) = abi::Header::decode_as(self.magic, &header) else {
            self.usable = false;
            return Err(Error::Protocol);
        };
        if response.op != op || response.tag != self.tag {
            self.usable = false;
            return Err(Error::Protocol);
        }
        if let Err(error) = self.read_exact(&mut buf[..response.len]) {
            self.usable = false;
            return Err(error);
        }
        if response.status != abi::OK {
            return Err(Error::Rejected(response.status));
        }
        let out = result.get_mut(..response.len).ok_or(Error::TooLarge)?;
        out.copy_from_slice(&buf[..response.len]);
        Ok(out.len())
    }

    fn read_exact(&self, mut buf: &mut [u8]) -> Result<(), Error> {
        let start = sys_getticks();
        while !buf.is_empty() {
            let read = sys_read3(self.fd, buf);
            buf = buf.get_mut(read..).ok_or(Error::Protocol)?;
            if sys_getticks().wrapping_sub(start) >= 500 {
                return Err(Error::Timeout);
            }
            core::hint::spin_loop();
        }
        Ok(())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        sys_close(self.fd);
    }
}
