//! Per-open Venus contexts. Only the typed Vulkan calls below can reach the renderer.

mod wsi;

use core::ptr::{read_volatile, write_volatile};
use x86_64::instructions::interrupts::without_interrupts;

use crate::mm::{dma::MmioMapping, page_alloc::PAGE_SIZE};

use super::{Error, Gpu, HEADER, OK_NODATA, abi, abi::venus as vk, get_u32, put_u32, venus, virgl};

const CREATE_BLOB: u32 = 0x010c;
const MAP_BLOB: u32 = 0x0208;
const OK_MAP: u32 = 0x1106;
const HOST3D: u32 = 2;
const MAPPABLE: u32 = 1;
const SET_REPLY_STREAM: u32 = 178;
const VK_API_1_1: u32 = (1 << 22) | (1 << 12);

pub(super) struct Session {
    context: u32,
    blob: u32,
    created: bool,
    mapped: bool,
    reply: Option<MmioMapping>,
    present: Option<wsi::PresentMap>,
}

impl Session {
    pub(super) fn open(gpu: &mut Gpu, context: u32, slot: usize) -> Result<Self, Error> {
        let blob = 0x800 + slot as u32;
        let offset = ((slot + 1) * PAGE_SIZE) as u64;
        let mut ctx = [0; 72];
        let name = b"DoglinkOS static Venus ICD";
        put_u32(&mut ctx, 0, name.len() as u32);
        put_u32(&mut ctx, 4, 4);
        ctx[8..8 + name.len()].copy_from_slice(name);
        gpu.control_in_context(context, virgl::CTX_CREATE, &ctx, HEADER, OK_NODATA)?;
        let mut session = Self {
            context,
            blob,
            created: false,
            mapped: false,
            reply: None,
            present: None,
        };
        let setup = (|| {
            let mut create = [0; 32];
            put_u32(&mut create, 0, blob);
            put_u32(&mut create, 4, HOST3D);
            put_u32(&mut create, 8, MAPPABLE);
            create[24..32].copy_from_slice(&(PAGE_SIZE as u64).to_le_bytes());
            gpu.control_in_context(context, CREATE_BLOB, &create, HEADER, OK_NODATA)?;
            session.created = true;
            let mut map = [0; 16];
            put_u32(&mut map, 0, blob);
            map[8..16].copy_from_slice(&offset.to_le_bytes());
            let info = gpu.control(MAP_BLOB, &map, HEADER + 8, OK_MAP)?;
            session.mapped = true;
            if info.len() != HEADER + 8 || !matches!(get_u32(info, HEADER) & 15, 1..=3) {
                return Err(Error::Venus("reply blob map response"));
            }
            session.reply = Some(without_interrupts(|| {
                gpu.pci.map_host_visible(offset, PAGE_SIZE)
            })?);
            Ok(())
        })();
        if let Err(error) = setup {
            if !matches!(error, Error::Timeout | Error::Queue) {
                session.close(gpu)?;
            }
            return Err(error);
        }
        Ok(session)
    }

    pub(super) fn close(&mut self, gpu: &mut Gpu) -> Result<(), Error> {
        if self.context != 0 {
            gpu.control_in_context(self.context, virgl::CTX_DESTROY, &[], HEADER, OK_NODATA)?;
            self.unmap_present(gpu)?;
            self.context = 0;
        }
        self.reply = None;
        let mut id = [0; 8];
        put_u32(&mut id, 0, self.blob);
        if self.mapped {
            // QEMU must finish releasing the host mapping before this command completes.
            gpu.command_unfenced(venus::UNMAP_BLOB, &id)?;
            self.mapped = false;
        }
        if self.created {
            gpu.command(virgl::RESOURCE_UNREF, &id)?;
            self.created = false;
        }
        Ok(())
    }

    pub(super) fn call(
        &mut self,
        gpu: &mut Gpu,
        body: &[u8],
        reply: &mut [u8],
    ) -> Result<usize, CallError> {
        if body.is_empty() || body.len() % 4 != 0 || body.len() > abi::MAX_PAYLOAD {
            return Err(CallError::Invalid);
        }
        let mut args = [0; 1 + vk::MAX_ARGS];
        for (index, value) in args[..body.len() / 4].iter_mut().enumerate() {
            *value = get_u32(body, index * 4);
        }
        let opcode = args[0];
        let args = &args[1..body.len() / 4];
        if (vk::DISPLAY_INFO..=vk::PRESENT).contains(&opcode) {
            return self.local_call(gpu, opcode, args, reply);
        }
        let mut request = Wire::new(self.blob, opcode);
        let len = request.encode(opcode, args).ok_or(CallError::Invalid)?;
        let reply = reply.get_mut(..len).ok_or(CallError::Invalid)?;
        let mapped = self.reply.as_ref().ok_or(CallError::Invalid)?.as_ptr();
        for i in 0..len {
            unsafe { write_volatile(mapped.add(i), 0xff) };
        }
        put_u32(&mut request.bytes, 0, (request.len - 8) as u32);
        gpu.control_with_ring(
            self.context,
            Some(0),
            virgl::SUBMIT_3D,
            &request.bytes[..request.len],
            HEADER,
            OK_NODATA,
        )
        .map_err(CallError::Transport)?;
        for (i, byte) in reply.iter_mut().enumerate() {
            *byte = unsafe { read_volatile(mapped.add(i)) };
        }
        if get_u32(reply, 0) != opcode {
            return Err(CallError::Rejected);
        }
        Ok(len)
    }
}

pub(super) enum CallError {
    Invalid,
    Rejected,
    Status(u16),
    Transport(Error),
}

struct Wire {
    bytes: [u8; 256],
    len: usize,
}

impl Wire {
    fn new(blob: u32, opcode: u32) -> Self {
        let mut req = Self {
            bytes: [0; 256],
            len: 8,
        };
        req.words(&[SET_REPLY_STREAM, 0]);
        req.wide(1);
        req.word(blob);
        req.wide(0);
        req.wide(PAGE_SIZE as u32);
        req.words(&[opcode, 1]);
        req
    }

    fn word(&mut self, word: u32) {
        put_u32(&mut self.bytes, self.len, word);
        self.len += 4;
    }

    fn words(&mut self, words: &[u32]) {
        for &word in words {
            self.word(word);
        }
    }

    fn wide(&mut self, word: u32) {
        self.words(&[word, 0]);
    }

    fn structure(&mut self, tag: u32) {
        self.word(tag);
        self.wide(0);
    }

    fn create(&mut self, id: u32) -> usize {
        self.wide(0);
        self.wide(1);
        self.wide(id);
        24
    }

    fn destroy(&mut self, parent: u32, id: u32) -> usize {
        self.wide(parent);
        self.wide(id);
        self.wide(0);
        4
    }

    fn encode(&mut self, op: u32, args: &[u32]) -> Option<usize> {
        let n = match (op, args) {
            (vk::ENUM_INSTANCE_VERSION, []) => {
                self.wide(1);
                20
            }
            (vk::CREATE_INSTANCE, [id]) => {
                self.wide(1);
                self.structure(1);
                self.word(0);
                self.wide(1);
                self.structure(0);
                self.wide(0);
                self.word(0);
                self.wide(0);
                self.word(0);
                self.word(VK_API_1_1);
                self.words(&[0; 6]);
                self.create(*id)
            }
            (vk::DESTROY_INSTANCE | vk::DESTROY_DEVICE, [id]) => {
                self.wide(*id);
                self.wide(0);
                4
            }
            (vk::ENUM_PHYSICAL, [instance, count]) if *count as usize <= vk::MAX_DEVICES => {
                self.wide(*instance);
                self.wide(1);
                self.word(*count);
                self.wide(*count);
                for i in 0..*count {
                    self.wide(vk::FIRST_PHYSICAL + i);
                }
                28 + *count as usize * 8
            }
            (vk::GET_QUEUE_FAMILIES, [physical, count]) if *count as usize <= vk::MAX_FAMILIES => {
                self.wide(*physical);
                self.wide(1);
                self.word(*count);
                self.wide(*count);
                24 + *count as usize * 24
            }
            (vk::CREATE_DEVICE, [physical, id, family, priority])
                if (0.0..=1.0).contains(&f32::from_bits(*priority)) =>
            {
                self.wide(*physical);
                self.wide(1);
                self.structure(3);
                self.words(&[0, 1]);
                self.wide(1);
                self.structure(2);
                self.words(&[0, *family, 1]);
                self.wide(1);
                self.word(*priority);
                self.words(&[0; 8]);
                self.create(*id)
            }
            (vk::GET_QUEUE, [device, family, id]) => {
                self.wide(*device);
                self.wide(1);
                self.word(1_000_145_003);
                self.wide(1);
                self.structure(1_000_384_005);
                // Venus reserves ring 0 for CPU replies; the single device queue takes ring 1.
                self.words(&[1, 0, *family, 0]);
                self.wide(1);
                self.wide(*id);
                20
            }
            (vk::CREATE_COMMAND_POOL, [device, id, family, flags]) if *flags & !3 == 0 => {
                self.wide(*device);
                self.wide(1);
                self.structure(39);
                self.words(&[*flags, *family]);
                self.create(*id)
            }
            (vk::CREATE_QUERY_POOL, [device, id, count])
                if (1..=vk::MAX_QUERIES).contains(count) =>
            {
                self.wide(*device);
                self.wide(1);
                self.structure(11);
                self.words(&[0, 2, *count, 0]);
                self.create(*id)
            }
            (vk::CREATE_FENCE, [device, id]) => {
                self.wide(*device);
                self.wide(1);
                self.structure(8);
                self.word(0);
                self.create(*id)
            }
            (
                vk::DESTROY_COMMAND_POOL | vk::DESTROY_QUERY_POOL | vk::DESTROY_FENCE,
                [device, id],
            ) => self.destroy(*device, *id),
            (vk::GET_FENCE_STATUS, [device, id]) => {
                self.wide(*device);
                self.wide(*id);
                8
            }
            (vk::ALLOCATE_COMMAND_BUFFER, [device, pool, id]) => {
                self.wide(*device);
                self.wide(1);
                self.structure(40);
                self.wide(*pool);
                self.words(&[0, 1]);
                self.wide(1);
                self.wide(*id);
                24
            }
            (vk::FREE_COMMAND_BUFFER, [device, pool, id]) => {
                self.wide(*device);
                self.wide(*pool);
                self.word(1);
                self.wide(1);
                self.wide(*id);
                4
            }
            (vk::BEGIN_COMMAND_BUFFER, [id, flags]) if *flags & !1 == 0 => {
                self.wide(*id);
                self.wide(1);
                self.structure(42);
                self.word(*flags);
                self.wide(0);
                8
            }
            (vk::END_COMMAND_BUFFER, [id]) => {
                self.wide(*id);
                8
            }
            (vk::RESET_COMMAND_BUFFER, [id, flags]) if *flags & !1 == 0 => {
                self.wide(*id);
                self.word(*flags);
                8
            }
            (vk::RESET_QUERY_POOL, [id, pool, first, count])
                if *count != 0 && first.checked_add(*count)? <= vk::MAX_QUERIES =>
            {
                self.wide(*id);
                self.wide(*pool);
                self.words(&[*first, *count]);
                4
            }
            (vk::WRITE_TIMESTAMP, [id, pool, query, stage])
                if *query < vk::MAX_QUERIES && matches!(*stage, 1 | 0x2000) =>
            {
                self.wide(*id);
                self.word(*stage);
                self.wide(*pool);
                self.word(*query);
                4
            }
            (vk::QUEUE_SUBMIT, [queue, cmd, fence]) if *fence != 0 => {
                self.wide(*queue);
                self.word(1);
                self.wide(1);
                self.structure(4);
                self.words(&[0; 5]);
                self.word(1);
                self.wide(1);
                self.wide(*cmd);
                self.words(&[0; 3]);
                self.wide(*fence);
                8
            }
            (vk::GET_QUERY_RESULTS, [device, pool, first, count])
                if *count != 0 && first.checked_add(*count)? <= vk::MAX_QUERIES =>
            {
                self.wide(*device);
                self.wide(*pool);
                self.words(&[*first, *count]);
                self.wide(*count * 8);
                self.wide(*count * 8);
                self.wide(8);
                self.word(1);
                16 + *count as usize * 8
            }
            _ => return self.encode_wsi(op, args),
        };
        Some(n)
    }
}
