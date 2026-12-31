use super::*;
use crate::virtio_gpu::abi;

const PRESENT_OFFSET: u64 = 16 * 1024 * 1024;
const STAGING_BUFFER: u32 = 0x320;
const STAGING_MEMORY: u32 = 0x321;
const STAGING_COMMAND: u32 = 0x323;
const IMAGE_FIRST: u32 = 0x300;
const IMAGE_END: u32 = IMAGE_FIRST + 6;
const IMAGE_MEMORY_FIRST: u32 = 0x310;
const IMAGE_MEMORY_END: u32 = IMAGE_MEMORY_FIRST + 6;
const APP_BUFFER: u32 = 0x330;
const APP_MEMORY: u32 = 0x331;
const APP_COMMAND: u32 = 0x23;
const MAX_IMAGE_ALLOC: u32 = 64 * 1024 * 1024;

pub(super) struct PresentMap {
    resource: u32,
    len: usize,
    map: MmioMapping,
}

fn display(gpu: &Gpu) -> Option<(u32, u32, usize)> {
    let bytes = gpu.width.checked_mul(gpu.height)?.checked_mul(4)?;
    if gpu.active == 0
        || gpu.desktop.is_none()
        || bytes == 0
        || bytes > vk::MAX_PRESENT_BYTES
        || gpu.pci.host_visible_size() < PRESENT_OFFSET + u64::from(vk::MAX_PRESENT_BYTES)
    {
        return None;
    }
    Some((gpu.width, gpu.height, bytes as usize))
}

impl Session {
    pub(super) fn local_call(
        &mut self,
        gpu: &mut Gpu,
        op: u32,
        args: &[u32],
        reply: &mut [u8],
    ) -> Result<usize, CallError> {
        let len = match (op, args) {
            (vk::DISPLAY_INFO, []) => {
                let (width, height, _) = display(gpu).ok_or(CallError::Status(abi::NOT_FOUND))?;
                put_u32(reply, 4, width);
                put_u32(reply, 8, height);
                12
            }
            (vk::PRESENT_MAP, [STAGING_MEMORY, len]) => {
                if self.present.is_some() || gpu.venus_present_owner.is_some() {
                    return Err(CallError::Status(abi::STATE));
                }
                let (_, _, bytes) = display(gpu).ok_or(CallError::Status(abi::NOT_FOUND))?;
                let len = *len as usize;
                if !(bytes..=vk::MAX_PRESENT_BYTES as usize).contains(&len) || len % PAGE_SIZE != 0
                {
                    return Err(CallError::Invalid);
                }
                self.map_present(gpu, len).map_err(CallError::Transport)?;
                4
            }
            (vk::PRESENT_UNMAP, []) => {
                self.unmap_present(gpu).map_err(CallError::Transport)?;
                4
            }
            (vk::PRESENT, [width, height]) => {
                let (w, h, bytes) = display(gpu).ok_or(CallError::Status(abi::NOT_FOUND))?;
                if (*width, *height) != (w, h) {
                    return Err(CallError::Status(abi::NOT_FOUND));
                }
                let map = self
                    .present
                    .as_ref()
                    .filter(|map| map.len >= bytes)
                    .ok_or(CallError::Invalid)?;
                if gpu.venus_present_owner != Some(self.context) {
                    return Err(CallError::Invalid);
                }
                let src = map.map.as_ptr().cast::<u32>();
                let dst = gpu.desktop.as_ref().unwrap().as_ptr().cast::<u32>();
                for i in 0..bytes / 4 {
                    unsafe { dst.add(i).write(read_volatile(src.add(i)) & 0x00ff_ffff) };
                }
                gpu.present().map_err(CallError::Transport)?;
                4
            }
            _ => return Err(CallError::Invalid),
        };
        put_u32(reply, 0, op);
        Ok(len)
    }

    fn map_present(&mut self, gpu: &mut Gpu, len: usize) -> Result<(), Error> {
        let resource = self.blob + 0x10;
        let mut create = [0; 32];
        put_u32(&mut create, 0, resource);
        put_u32(&mut create, 4, HOST3D);
        put_u32(&mut create, 8, MAPPABLE);
        put_u32(&mut create, 16, STAGING_MEMORY);
        create[24..32].copy_from_slice(&(len as u64).to_le_bytes());
        gpu.control_in_context(self.context, CREATE_BLOB, &create, HEADER, OK_NODATA)?;

        let mut id = [0; 16];
        put_u32(&mut id, 0, resource);
        id[8..].copy_from_slice(&PRESENT_OFFSET.to_le_bytes());
        let mut mapped = false;
        let result = (|| {
            let response = gpu.control(MAP_BLOB, &id, HEADER + 8, OK_MAP)?;
            mapped = true;
            if response.len() != HEADER + 8 || !matches!(get_u32(response, HEADER) & 15, 1..=3) {
                return Err(Error::Venus("present blob map response"));
            }
            without_interrupts(|| gpu.pci.map_host_visible(PRESENT_OFFSET, len))
        })();
        match result {
            Ok(map) => {
                self.present = Some(PresentMap { resource, len, map });
                gpu.venus_present_owner = Some(self.context);
                Ok(())
            }
            Err(error) => {
                if !matches!(error, Error::Timeout | Error::Queue) {
                    if mapped {
                        gpu.command_unfenced(venus::UNMAP_BLOB, &id[..8])?;
                    }
                    gpu.command(virgl::RESOURCE_UNREF, &id[..8])?;
                }
                Err(error)
            }
        }
    }

    pub(super) fn unmap_present(&mut self, gpu: &mut Gpu) -> Result<(), Error> {
        if let Some(present) = self.present.take() {
            let mut id = [0; 8];
            put_u32(&mut id, 0, present.resource);
            gpu.command_unfenced(venus::UNMAP_BLOB, &id)?;
            gpu.command(virgl::RESOURCE_UNREF, &id)?;
            gpu.venus_present_owner = None;
        }
        Ok(())
    }
}

fn image_id(id: u32) -> bool {
    (IMAGE_FIRST..IMAGE_END).contains(&id)
}
fn image_memory(id: u32) -> bool {
    (IMAGE_MEMORY_FIRST..IMAGE_MEMORY_END).contains(&id)
}

impl Wire {
    pub(super) fn encode_wsi(&mut self, op: u32, args: &[u32]) -> Option<usize> {
        let n = match (op, args) {
            (vk::MEMORY_PROPERTIES, [physical]) => {
                self.wide(*physical);
                self.wide(1);
                self.wide(32);
                self.wide(16);
                vk::MEMORY_PROPERTIES_REPLY
            }
            (vk::CREATE_IMAGE, [device, id, width, height])
                if image_id(*id) && extent_valid(*width, *height) =>
            {
                self.wide(*device);
                self.wide(1);
                self.structure(14);
                self.words(&[0, 1, 44, *width, *height, 1, 1, 1, 1, 0, 3, 0, 0]);
                self.wide(0);
                self.word(0);
                self.create(*id)
            }
            (vk::CREATE_BUFFER, [device, id, size, usage])
                if (*id == STAGING_BUFFER || *id == APP_BUFFER)
                    && (1..=vk::MAX_PRESENT_BYTES).contains(size)
                    && *usage != 0
                    && *usage & !3 == 0 =>
            {
                self.wide(*device);
                self.wide(1);
                self.structure(12);
                self.word(0);
                self.wide(*size);
                self.words(&[*usage, 0, 0]);
                self.wide(0);
                self.create(*id)
            }
            (vk::BUFFER_REQUIREMENTS | vk::IMAGE_REQUIREMENTS, [device, id])
                if (op == vk::BUFFER_REQUIREMENTS
                    && matches!(*id, STAGING_BUFFER | APP_BUFFER))
                    || (op == vk::IMAGE_REQUIREMENTS && image_id(*id)) =>
            {
                self.wide(*device);
                self.wide(*id);
                self.wide(1);
                32
            }
            (vk::ALLOCATE_MEMORY, [device, memory, size, index])
                if (image_memory(*memory) && (1..=MAX_IMAGE_ALLOC).contains(size)
                    || matches!(*memory, STAGING_MEMORY | APP_MEMORY)
                        && (1..=vk::MAX_PRESENT_BYTES).contains(size))
                    && *index < 32 =>
            {
                self.wide(*device);
                self.wide(1);
                self.structure(5);
                self.wide(*size);
                self.word(*index);
                self.create(*memory)
            }
            (vk::BIND_BUFFER_MEMORY | vk::BIND_IMAGE_MEMORY, [device, id, memory])
                if (op == vk::BIND_BUFFER_MEMORY
                    && ((*id == STAGING_BUFFER && *memory == STAGING_MEMORY)
                        || (*id == APP_BUFFER && *memory == APP_MEMORY)))
                    || (op == vk::BIND_IMAGE_MEMORY && image_id(*id) && *memory == *id + 0x10) =>
            {
                self.wide(*device);
                self.wide(*id);
                self.wide(*memory);
                self.wide(0);
                8
            }
            (vk::DESTROY_IMAGE | vk::DESTROY_BUFFER | vk::FREE_MEMORY, [device, id])
                if match op {
                    vk::DESTROY_IMAGE => image_id(*id),
                    vk::DESTROY_BUFFER => matches!(*id, STAGING_BUFFER | APP_BUFFER),
                    _ => matches!(*id, STAGING_MEMORY | APP_MEMORY) || image_memory(*id),
                } =>
            {
                self.destroy(*device, *id)
            }
            (vk::FILL_BUFFER, [cmd, buffer, offset_lo, offset_hi, size_lo, size_hi, data])
                if matches!(*cmd, APP_COMMAND | STAGING_COMMAND)
                    && matches!(*buffer, STAGING_BUFFER | APP_BUFFER)
                    && (*offset_lo | *offset_hi | *size_lo | *size_hi) & 3 == 0 =>
            {
                self.wide(*cmd);
                self.wide(*buffer);
                self.words(&[*offset_lo, *offset_hi]);
                self.words(&[*size_lo, *size_hi]);
                self.word(*data);
                4
            }
            (
                vk::COPY_BUFFER,
                [
                    cmd,
                    src,
                    dst,
                    src_lo,
                    src_hi,
                    dst_lo,
                    dst_hi,
                    size_lo,
                    size_hi,
                ],
            ) if matches!(*cmd, APP_COMMAND | STAGING_COMMAND)
                && matches!(*src, STAGING_BUFFER | APP_BUFFER)
                && matches!(*dst, STAGING_BUFFER | APP_BUFFER)
                && (*src_lo | *src_hi | *dst_lo | *dst_hi | *size_lo | *size_hi) & 3 == 0 =>
            {
                self.wide(*cmd);
                self.wide(*src);
                self.wide(*dst);
                self.word(1);
                self.wide(1);
                self.words(&[*src_lo, *src_hi]);
                self.words(&[*dst_lo, *dst_hi]);
                self.words(&[*size_lo, *size_hi]);
                4
            }
            (
                vk::COPY_BUFFER_TO_IMAGE,
                [cmd, src, image, layout, offset_lo, offset_hi, width, height],
            ) if *cmd == APP_COMMAND
                && matches!(*src, STAGING_BUFFER | APP_BUFFER)
                && image_id(*image)
                && *layout == 7
                && extent_valid(*width, *height)
                && (*offset_lo | *offset_hi) & 3 == 0 =>
            {
                self.wide(*cmd);
                self.wide(*src);
                self.wide(*image);
                self.word(*layout);
                self.word(1);
                self.wide(1);
                self.words(&[*offset_lo, *offset_hi]);
                self.words(&[0, 0, 1, 0, 0, 1, 0, 0, 0, *width, *height, 1]);
                4
            }
            (vk::CLEAR_COLOR_IMAGE, [APP_COMMAND, id, layout, r, g, b, a])
                if image_id(*id) && matches!(*layout, 1 | 7) =>
            {
                self.wide(APP_COMMAND);
                self.wide(*id);
                self.word(*layout);
                self.wide(1);
                self.word(2);
                self.wide(4);
                self.words(&[*r, *g, *b, *a]);
                self.word(1);
                self.wide(1);
                self.color_range();
                4
            }
            (vk::PIPELINE_BARRIER, [cmd, marker, src, dst, src_access, dst_access])
                if matches!(*cmd, APP_COMMAND | STAGING_COMMAND)
                    && *marker == 0
                    && *src != 0
                    && *dst != 0
                    && (*src | *dst | *src_access | *dst_access) & !0x1ffff == 0 =>
            {
                self.wide(*cmd);
                self.words(&[*src, *dst, 0]);
                self.word(1);
                self.wide(1);
                self.structure(46);
                self.words(&[*src_access, *dst_access]);
                self.word(0);
                self.wide(0);
                self.word(0);
                self.wide(0);
                4
            }
            (vk::PIPELINE_BARRIER, [cmd, id, old, new, src, dst, src_access, dst_access])
                if matches!(*cmd, APP_COMMAND | STAGING_COMMAND)
                    && image_id(*id)
                    && matches!(*old, 0 | 1 | 7)
                    && matches!(*new, 1 | 7)
                    && *src != 0
                    && *dst != 0
                    && (*src | *dst) & !0x1ffff == 0
                    && (*src_access | *dst_access) & !0x1ffff == 0 =>
            {
                self.wide(*cmd);
                self.words(&[*src, *dst, 0]);
                self.words(&[0; 6]);
                self.word(1);
                self.wide(1);
                self.structure(45);
                self.words(&[*src_access, *dst_access, *old, *new, u32::MAX, u32::MAX]);
                self.wide(*id);
                self.color_range();
                4
            }
            (vk::PIPELINE_BARRIER, [STAGING_COMMAND, 0x1000, 0x4000, 0x1000, 0x2000]) => {
                self.wide(STAGING_COMMAND);
                self.words(&[0x1000, 0x4000, 0, 1]);
                self.wide(1);
                self.structure(46);
                self.words(&[0x1000, 0x2000]);
                self.words(&[0; 6]);
                4
            }
            (vk::COPY_IMAGE_TO_BUFFER, [STAGING_COMMAND, image, STAGING_BUFFER, w, h])
                if image_id(*image) && extent_valid(*w, *h) =>
            {
                self.wide(STAGING_COMMAND);
                self.wide(*image);
                self.word(1);
                self.wide(STAGING_BUFFER);
                self.word(1);
                self.wide(1);
                self.wide(0);
                self.words(&[0, 0, 1, 0, 0, 1, 0, 0, 0, *w, *h, 1]);
                4
            }
            _ => return None,
        };
        Some(n)
    }

    fn color_range(&mut self) {
        self.words(&[1, 0, 1, 0, 1]);
    }
}

fn extent_valid(w: u32, h: u32) -> bool {
    w != 0
        && h != 0
        && w.checked_mul(h)
            .and_then(|n| n.checked_mul(4))
            .is_some_and(|n| n <= vk::MAX_PRESENT_BYTES)
}
