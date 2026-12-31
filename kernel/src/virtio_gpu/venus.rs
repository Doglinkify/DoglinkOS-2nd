//! Boot-only Venus smoke test. Wire format 1, as in Mesa's generated
//! vn_protocol_driver_{transport,instance}.h and virglrenderer venus_hw.h.

use crate::mm::{dma::MmioMapping, page_alloc::PAGE_SIZE};

use super::{Error, Gpu, HEADER, OK_NODATA, get_u32, put_u32, virgl};

const RESOURCE_BLOB: u32 = 1 << 3;
const CONTEXT_INIT: u32 = 1 << 4;
pub(super) const FEATURES: u32 = RESOURCE_BLOB | CONTEXT_INIT;
const CAPSET: u32 = 4;
const CONTEXT: u32 = 2;
const BLOB: u32 = 4;
const CREATE_BLOB: u32 = 0x010c;
const MAP_BLOB: u32 = 0x0208;
pub(super) const UNMAP_BLOB: u32 = 0x0209;
const OK_MAP: u32 = 0x1106;
const BLOB_HOST3D: u32 = 2;
const MAPPABLE: u32 = 1;
const VK_CREATE_INSTANCE: u32 = 0;
const VK_DESTROY_INSTANCE: u32 = 1;
const VK_ENUMERATE_PHYSICAL_DEVICES: u32 = 2;
const VK_ENUMERATE_INSTANCE_VERSION: u32 = 137;
const SET_REPLY_STREAM: u32 = 178;
const VK_API_1_1: u32 = (1 << 22) | (1 << 12);
const VK_INSTANCE_ID: u64 = 1;

#[derive(Debug)]
pub struct VenusInfo {
    pub api_version: u32,
    pub physical_devices: u32,
    pub host_visible_bytes: u64,
}

impl Gpu {
    pub(super) fn venus_selftest(&mut self) -> Result<Option<VenusInfo>, Error> {
        if self.features & (FEATURES | virgl::FEATURE) != FEATURES | virgl::FEATURE {
            return Ok(None);
        }
        let mut capset = None;
        for index in 0..self.pci.capset_count().min(32) {
            let info = self.capset_info(index)?;
            if info.id == CAPSET {
                capset = Some(info);
                break;
            }
        }
        let Some(capset) = capset else {
            return Ok(None);
        };
        if !(20..=3072).contains(&capset.len) {
            return Err(Error::Venus("capset length"));
        }
        let payload = self.capset_payload(capset)?;
        if get_u32(payload, 0) != 1 || get_u32(payload, 16) != 1 {
            return Err(Error::Venus(
                "wire format or shared reply blobs unsupported",
            ));
        }
        let mut ctx = [0; 72];
        let name = b"DoglinkOS Venus smoke test";
        put_u32(&mut ctx, 0, name.len() as u32);
        put_u32(&mut ctx, 4, CAPSET);
        ctx[8..8 + name.len()].copy_from_slice(name);
        self.control_in_context(CONTEXT, virgl::CTX_CREATE, &ctx, HEADER, OK_NODATA)?;

        let mut blob_created = false;
        let mut blob_mapped = false;
        let probe = (|| {
            let mut blob = [0; 32];
            put_u32(&mut blob, 0, BLOB);
            put_u32(&mut blob, 4, BLOB_HOST3D);
            put_u32(&mut blob, 8, MAPPABLE);
            blob[24..32].copy_from_slice(&(PAGE_SIZE as u64).to_le_bytes());
            self.control_in_context(CONTEXT, CREATE_BLOB, &blob, HEADER, OK_NODATA)?;
            blob_created = true;
            let mut map = [0; 16];
            put_u32(&mut map, 0, BLOB);
            let info = self.control(MAP_BLOB, &map, HEADER + 8, OK_MAP)?;
            blob_mapped = true;
            if info.len() != HEADER + 8 || !matches!(get_u32(info, HEADER) & 0xf, 1..=3) {
                return Err(Error::Venus("blob map response"));
            }
            let reply = self.pci.map_host_visible(0, PAGE_SIZE)?;
            self.venus_vulkan_roundtrip(&reply)
        })();
        // Destroy the context before releasing the blob used by its reply stream.
        self.control_in_context(CONTEXT, virgl::CTX_DESTROY, &[], HEADER, OK_NODATA)?;
        let mut id = [0; 8];
        put_u32(&mut id, 0, BLOB);
        if blob_mapped {
            // QEMU suspends unmap until its host mapping is released; keep it off the fence queue.
            self.command_unfenced(UNMAP_BLOB, &id)?;
        }
        if blob_created {
            self.command(virgl::RESOURCE_UNREF, &id)?;
        }
        probe.map(Some)
    }

    fn venus_vulkan_roundtrip(&mut self, reply: &MmioMapping) -> Result<VenusInfo, Error> {
        let mut cmd = Cmd::with_reply();
        cmd.call(VK_ENUMERATE_INSTANCE_VERSION, true);
        cmd.u64(1);
        let result = cmd.request(self, reply, VK_ENUMERATE_INSTANCE_VERSION)?;
        let api_version = result[4];
        if result[2] != 1 || result[3] != 0 || api_version < VK_API_1_1 || api_version >> 29 != 0 {
            return Err(Error::Venus("invalid vkEnumerateInstanceVersion reply"));
        }

        let mut cmd = Cmd::with_reply();
        cmd.call(VK_CREATE_INSTANCE, true);
        cmd.u64(1); // pCreateInfo
        cmd.u32(1); // VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO
        cmd.u64(0); // pNext
        cmd.u32(0); // flags
        cmd.u64(1); // pApplicationInfo
        cmd.u32(0); // VK_STRUCTURE_TYPE_APPLICATION_INFO
        cmd.u64(0); // pNext
        cmd.u64(0); // application name
        cmd.u32(0); // application version
        cmd.u64(0); // engine name
        cmd.u32(0); // engine version
        cmd.u32(VK_API_1_1);
        cmd.u32(0); // layer count
        cmd.u64(0); // layer names
        cmd.u32(0); // extension count
        cmd.u64(0); // extension names
        cmd.u64(0); // pAllocator
        cmd.u64(1); // pInstance
        cmd.u64(VK_INSTANCE_ID);
        let result = cmd.request(self, reply, VK_CREATE_INSTANCE)?;
        if result[2] != 1
            || result[3] != 0
            || u64::from(result[4]) | (u64::from(result[5]) << 32) != VK_INSTANCE_ID
        {
            return Err(Error::Venus("invalid vkCreateInstance reply"));
        }

        let mut cmd = Cmd::with_reply();
        cmd.call(VK_ENUMERATE_PHYSICAL_DEVICES, true);
        cmd.u64(VK_INSTANCE_ID);
        cmd.u64(1); // pPhysicalDeviceCount
        cmd.u32(0);
        cmd.u64(0); // count-only query
        let enumerate = cmd.request(self, reply, VK_ENUMERATE_PHYSICAL_DEVICES);
        let mut destroy = Cmd::new();
        destroy.call(VK_DESTROY_INSTANCE, false);
        destroy.u64(VK_INSTANCE_ID);
        destroy.u64(0); // pAllocator
        destroy.submit(self)?;
        let result = enumerate?;
        let physical_devices = result[4];
        if result[2] != 1 || result[3] != 0 || physical_devices == 0 || result[5..7] != [0, 0] {
            return Err(Error::Venus(
                "invalid or empty vkEnumeratePhysicalDevices reply",
            ));
        }
        Ok(VenusInfo {
            api_version,
            physical_devices,
            host_visible_bytes: self.pci.host_visible_size(),
        })
    }
}

struct Cmd {
    bytes: [u8; 192],
    len: usize,
}

impl Cmd {
    fn new() -> Self {
        Self {
            bytes: [0; 192],
            len: 8,
        }
    }

    fn with_reply() -> Self {
        let mut cmd = Self::new();
        cmd.call(SET_REPLY_STREAM, false);
        cmd.u64(1);
        cmd.u32(BLOB);
        cmd.u64(0);
        cmd.u64(PAGE_SIZE as u64);
        cmd
    }

    fn call(&mut self, op: u32, reply: bool) {
        self.u32(op);
        self.u32(u32::from(reply));
    }

    fn u32(&mut self, n: u32) {
        self.bytes[self.len..self.len + 4].copy_from_slice(&n.to_le_bytes());
        self.len += 4;
    }

    fn u64(&mut self, n: u64) {
        self.bytes[self.len..self.len + 8].copy_from_slice(&n.to_le_bytes());
        self.len += 8;
    }

    fn submit(mut self, gpu: &mut Gpu) -> Result<(), Error> {
        put_u32(&mut self.bytes, 0, (self.len - 8) as u32);
        // CPU ring 0 completes after the Venus decoder consumes the commands.
        gpu.control_with_ring(
            CONTEXT,
            Some(0),
            virgl::SUBMIT_3D,
            &self.bytes[..self.len],
            HEADER,
            OK_NODATA,
        )?;
        Ok(())
    }

    fn request(self, gpu: &mut Gpu, reply: &MmioMapping, expected: u32) -> Result<[u32; 8], Error> {
        let data = reply.as_ptr().cast::<u32>();
        let mut result = [0; 8];
        for i in 0..result.len() {
            unsafe { data.add(i).write_volatile(u32::MAX) };
        }
        self.submit(gpu)?;
        for (index, word) in result.iter_mut().enumerate() {
            *word = u32::from_le(unsafe { data.add(index).read_volatile() });
        }
        if result[0] != expected {
            return Err(Error::Venus("missing or mismatched Vulkan reply"));
        }
        if result[1] != 0 {
            return Err(Error::VenusVk {
                command: expected,
                code: result[1] as i32,
            });
        }
        Ok(result)
    }
}
