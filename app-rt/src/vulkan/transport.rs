use super::{
    VK_ERROR_NATIVE_WINDOW_IN_USE_KHR, VK_ERROR_OUT_OF_DATE_KHR, VK_ERROR_SURFACE_LOST_KHR,
    types::*,
};
use crate::virgl::{
    Device, Error,
    abi::{self, venus as wire},
};

const RESPONSE: usize = wire::MEMORY_PROPERTIES_REPLY;

pub(super) struct Transport(Device);

pub(super) struct Reply {
    bytes: [u8; RESPONSE],
    len: usize,
}

impl Reply {
    pub fn u32(&self, at: usize) -> Result<u32, VkResult> {
        Ok(u32::from_le_bytes(self.slice(at, 4)?.try_into().unwrap()))
    }

    pub fn u64(&self, at: usize) -> Result<u64, VkResult> {
        Ok(u64::from_le_bytes(self.slice(at, 8)?.try_into().unwrap()))
    }

    pub fn slice(&self, at: usize, len: usize) -> Result<&[u8], VkResult> {
        self.bytes[..self.len]
            .get(at..at + len)
            .ok_or(VK_ERROR_DEVICE_LOST)
    }

    pub fn status(&self) -> Result<VkResult, VkResult> {
        Ok(self.u32(4)? as i32)
    }

    pub fn success(&self) -> Result<(), VkResult> {
        match self.status()? {
            VK_SUCCESS => Ok(()),
            other => Err(other),
        }
    }

    pub fn handle(&self, id: u32) -> Result<(), VkResult> {
        self.success()?;
        if self.u64(8)? != 1 || self.u64(16)? != u64::from(id) {
            return Err(VK_ERROR_DEVICE_LOST);
        }
        Ok(())
    }
}

impl Transport {
    pub fn open() -> Result<Self, VkResult> {
        let mut dev =
            Device::open_as(wire::DEVICE, wire::MAGIC).map_err(|_| VK_ERROR_INCOMPATIBLE_DRIVER)?;
        dev.request(wire::OPEN, &[], &mut [])
            .map_err(|_| VK_ERROR_INITIALIZATION_FAILED)?;
        Ok(Self(dev))
    }

    pub fn close(&mut self) {
        let _ = self.0.request(wire::CLOSE, &[], &mut []);
    }

    pub fn call(&mut self, op: u32, args: &[u32]) -> Result<Reply, VkResult> {
        if args.len() > wire::MAX_ARGS {
            return Err(VK_ERROR_FEATURE_NOT_PRESENT);
        }
        let mut body = [0; (1 + wire::MAX_ARGS) * 4];
        let len = 4 * (1 + args.len());
        for (chunk, word) in body[..len]
            .chunks_exact_mut(4)
            .zip(core::iter::once(op).chain(args.iter().copied()))
        {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        let mut reply = Reply {
            bytes: [0; RESPONSE],
            len: 0,
        };
        reply.len = self
            .0
            .request(wire::CALL, &body[..len], &mut reply.bytes)
            .map_err(|failure| match failure {
                Error::Rejected(abi::STATE) if op == wire::PRESENT_MAP => {
                    VK_ERROR_NATIVE_WINDOW_IN_USE_KHR
                }
                Error::Rejected(abi::NOT_FOUND) if op == wire::PRESENT => VK_ERROR_OUT_OF_DATE_KHR,
                Error::Rejected(abi::NOT_FOUND) if op == wire::DISPLAY_INFO => {
                    VK_ERROR_SURFACE_LOST_KHR
                }
                Error::Rejected(abi::INVALID) => VK_ERROR_FEATURE_NOT_PRESENT,
                _ => VK_ERROR_DEVICE_LOST,
            })?;
        if reply.u32(0)? != op {
            return Err(VK_ERROR_DEVICE_LOST);
        }
        Ok(reply)
    }
}
