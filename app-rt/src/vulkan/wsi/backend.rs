use super::*;

const BUFFER: u32 = 0x320;
const MEMORY: u32 = 0x321;
const POOL: u32 = 0x322;
const COMMAND: u32 = 0x323;
const HOST_VISIBLE_COHERENT: u32 = 6;
const DEVICE_LOCAL: u32 = 1;
const HOST_STAGE: u32 = 0x4000;
const ALL_COMMANDS: u32 = 0x10000;
const ACCESS_HOST_READ: u32 = 0x2000;
const ACCESS_MEMORY_WRITE: u32 = 0x10000;
const ACCESS_TRANSFER_READ: u32 = 0x800;

pub(super) const fn image_id(slot: usize, i: usize) -> u32 {
    0x300 + (slot * MAX_IMAGES + i) as u32
}
fn image_memory(slot: usize, i: usize) -> u32 {
    image_id(slot, i) + 0x10
}

struct Requirements {
    size: u32,
    bits: u32,
}

fn requirements(s: &mut State, op: u32, object: u32) -> Result<Requirements, VkResult> {
    let reply = s.call(op, &[DEVICE, object])?;
    let size = u32::try_from(reply.u64(12)?).map_err(|_| VK_ERROR_FEATURE_NOT_PRESENT)?;
    let alignment = reply.u64(20)?;
    let bits = reply.u32(28)?;
    if reply.u64(4)? != 1 || size == 0 || !alignment.is_power_of_two() || bits == 0 {
        return Err(VK_ERROR_DEVICE_LOST);
    }
    Ok(Requirements { size, bits })
}

fn memory_type(s: &mut State, bits: u32, flags: u32) -> Result<Option<u32>, VkResult> {
    let reply = s.call(wire::MEMORY_PROPERTIES, &[s.physical_for_device])?;
    let count = reply.u32(12)?;
    if reply.u64(4)? != 1 || count > 32 || reply.u64(16)? != 32 {
        return Err(VK_ERROR_DEVICE_LOST);
    }
    for i in 0..count {
        if bits & (1 << i) != 0 && reply.u32(24 + i as usize * 8)? & flags == flags {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

pub(super) fn create_image(
    s: &mut State,
    slot: usize,
    i: usize,
    extent: VkExtent2D,
) -> Result<(), VkResult> {
    let id = image_id(slot, i);
    let memory = image_memory(slot, i);
    s.call(
        wire::CREATE_IMAGE,
        &[DEVICE, id, extent.width, extent.height],
    )?
    .handle(id)?;
    let mut allocated = false;
    let setup = (|| {
        let req = requirements(s, wire::IMAGE_REQUIREMENTS, id)?;
        let memory_type =
            memory_type(s, req.bits, DEVICE_LOCAL)?.unwrap_or(req.bits.trailing_zeros());
        s.call(
            wire::ALLOCATE_MEMORY,
            &[DEVICE, memory, req.size, memory_type],
        )?
        .handle(memory)?;
        allocated = true;
        s.call(wire::BIND_IMAGE_MEMORY, &[DEVICE, id, memory])?
            .success()
    })();
    if setup.is_err() {
        let _ = s.call(wire::DESTROY_IMAGE, &[DEVICE, id]);
        if allocated {
            let _ = s.call(wire::FREE_MEMORY, &[DEVICE, memory]);
        }
    }
    setup
}

pub(super) fn destroy_image(s: &mut State, slot: usize, i: usize) {
    let _ = s.call(wire::DESTROY_IMAGE, &[DEVICE, image_id(slot, i)]);
    let _ = s.call(wire::FREE_MEMORY, &[DEVICE, image_memory(slot, i)]);
}

pub(super) struct Staging {
    buffer: bool,
    memory: bool,
    mapped: bool,
    pool: bool,
}

impl Staging {
    pub(super) fn create(s: &mut State, extent: VkExtent2D) -> Result<Self, VkResult> {
        let bytes = extent
            .width
            .checked_mul(extent.height)
            .and_then(|n| n.checked_mul(4))
            .filter(|n| *n != 0 && *n <= wire::MAX_PRESENT_BYTES)
            .ok_or(VK_ERROR_FEATURE_NOT_PRESENT)?;
        let family = s.family.ok_or(VK_ERROR_DEVICE_LOST)?;
        let mut owner = Self {
            buffer: false,
            memory: false,
            mapped: false,
            pool: false,
        };
        let result = (|| {
            s.ensure_queue(family)?;
            s.call(
                wire::CREATE_BUFFER,
                &[DEVICE, BUFFER, bytes, VK_BUFFER_USAGE_TRANSFER_DST_BIT],
            )?
            .handle(BUFFER)?;
            owner.buffer = true;
            let req = requirements(s, wire::BUFFER_REQUIREMENTS, BUFFER)?;
            let memory_type = memory_type(s, req.bits, HOST_VISIBLE_COHERENT)?
                .ok_or(VK_ERROR_FEATURE_NOT_PRESENT)?;
            let size = req
                .size
                .checked_add(4095)
                .map(|size| size & !4095)
                .filter(|size| *size <= wire::MAX_PRESENT_BYTES)
                .ok_or(VK_ERROR_FEATURE_NOT_PRESENT)?;
            s.call(wire::ALLOCATE_MEMORY, &[DEVICE, MEMORY, size, memory_type])?
                .handle(MEMORY)?;
            owner.memory = true;
            s.call(wire::BIND_BUFFER_MEMORY, &[DEVICE, BUFFER, MEMORY])?
                .success()?;
            s.call(
                wire::CREATE_COMMAND_POOL,
                &[
                    DEVICE,
                    POOL,
                    family,
                    VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT,
                ],
            )?
            .handle(POOL)?;
            owner.pool = true;
            s.call(wire::ALLOCATE_COMMAND_BUFFER, &[DEVICE, POOL, COMMAND])?
                .handle(COMMAND)?;
            s.call(wire::PRESENT_MAP, &[MEMORY, size])?;
            owner.mapped = true;
            Ok(())
        })();
        if let Err(error) = result {
            owner.destroy(s);
            return Err(error);
        }
        Ok(owner)
    }

    pub(super) fn destroy(self, s: &mut State) {
        if self.mapped {
            let _ = s.call(wire::PRESENT_UNMAP, &[]);
        }
        if self.pool {
            let _ = s.call(wire::DESTROY_COMMAND_POOL, &[DEVICE, POOL]);
        }
        if self.buffer {
            let _ = s.call(wire::DESTROY_BUFFER, &[DEVICE, BUFFER]);
        }
        if self.memory {
            let _ = s.call(wire::FREE_MEMORY, &[DEVICE, MEMORY]);
        }
    }
}

pub(super) fn present(
    s: &mut State,
    slot: usize,
    index: usize,
    extent: VkExtent2D,
) -> Result<(), VkResult> {
    s.wait()?;
    let id = image_id(slot, index);
    s.call(
        wire::BEGIN_COMMAND_BUFFER,
        &[COMMAND, VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT],
    )?
    .success()?;
    s.call(
        wire::PIPELINE_BARRIER,
        &[
            COMMAND,
            id,
            VK_IMAGE_LAYOUT_GENERAL,
            VK_IMAGE_LAYOUT_GENERAL,
            ALL_COMMANDS,
            VK_PIPELINE_STAGE_TRANSFER_BIT,
            ACCESS_MEMORY_WRITE,
            ACCESS_TRANSFER_READ,
        ],
    )?;
    s.call(
        wire::COPY_IMAGE_TO_BUFFER,
        &[COMMAND, id, BUFFER, extent.width, extent.height],
    )?;
    s.call(
        wire::PIPELINE_BARRIER,
        &[
            COMMAND,
            VK_PIPELINE_STAGE_TRANSFER_BIT,
            HOST_STAGE,
            VK_ACCESS_TRANSFER_WRITE_BIT,
            ACCESS_HOST_READ,
        ],
    )?;
    s.call(wire::END_COMMAND_BUFFER, &[COMMAND])?.success()?;
    s.submit_fenced(COMMAND)?;
    s.wait_fence()?;
    s.call(wire::PRESENT, &[extent.width, extent.height])?;
    Ok(())
}
