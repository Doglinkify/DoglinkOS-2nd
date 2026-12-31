use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};
use spin::Mutex;
use x86_64::instructions::interrupts::without_interrupts;

use crate::mm::{dma::DmaBuffer, page_alloc::PAGE_SIZE};
use crate::vfs::{SeekFrom, VfsFile};

use super::{B8G8R8A8, Error, Gpu, HEADER, OK_NODATA, abi, get_u32, put_u32, venus_user, virgl};

const CLIENTS: usize = 4;
pub(super) const VENUS_WINDOW_BYTES: u64 = ((CLIENTS + 1) * PAGE_SIZE) as u64;
const RESOURCES: usize = 4;
const FIRST_CONTEXT: u32 = 0x100;
const FIRST_RESOURCE: u32 = 0x100;
const TO_HOST_3D: u32 = 0x0205;
const RENDER_TARGET: u32 = 1 << 1;
const SAMPLER_VIEW: u32 = 1 << 3;
const VERTEX_BUFFER: u32 = 1 << 4;
const TEXTURE_2D: u32 = 2;

static AVAILABLE: AtomicBool = AtomicBool::new(false);
static VENUS_AVAILABLE: AtomicBool = AtomicBool::new(false);
static SLOTS: [Mutex<Slot>; CLIENTS] = [const { Mutex::new(Slot::new()) }; CLIENTS];

#[derive(Clone, Copy, Eq, PartialEq)]
enum Backend {
    Virgl,
    Venus,
}

impl Backend {
    fn magic(self) -> [u8; 4] {
        match self {
            Self::Virgl => abi::MAGIC,
            Self::Venus => abi::venus::MAGIC,
        }
    }

    fn available(self) -> bool {
        match self {
            Self::Virgl => available(),
            Self::Venus => venus_available(),
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum State {
    Free,
    Idle,
    Pending,
    Busy,
    Reply,
    Closing,
}

struct Slot {
    state: State,
    backend: Backend,
    head: abi::Header,
    data: [u8; abi::MAX_PACKET],
    pos: usize,
    end: usize,
}

impl Slot {
    const fn new() -> Self {
        Self {
            state: State::Free,
            backend: Backend::Virgl,
            head: abi::Header {
                op: 0,
                status: 0,
                tag: 0,
                len: 0,
            },
            data: [0; abi::MAX_PACKET],
            pos: 0,
            end: 0,
        }
    }

    fn reply(&mut self, status: u16, body: &[u8]) {
        let mut header = [0; abi::HEADER];
        abi::Header {
            status,
            len: body.len(),
            ..self.head
        }
        .encode_as(self.backend.magic(), &mut header);
        self.data[..abi::HEADER].copy_from_slice(&header);
        self.data[abi::HEADER..abi::HEADER + body.len()].copy_from_slice(body);
        self.pos = 0;
        self.end = abi::HEADER + body.len();
        self.state = State::Reply;
    }
}

fn slot<R>(index: usize, f: impl FnOnce(&mut Slot) -> R) -> R {
    // The timer can switch from the idle worker to a syscall on this CPU.
    without_interrupts(|| f(&mut SLOTS[index].lock()))
}

pub(crate) fn available() -> bool {
    AVAILABLE.load(Ordering::Acquire)
}

pub(crate) fn venus_available() -> bool {
    VENUS_AVAILABLE.load(Ordering::Acquire)
}

pub(super) fn enable() {
    AVAILABLE.store(true, Ordering::Release);
}

pub(super) fn enable_venus() {
    VENUS_AVAILABLE.store(true, Ordering::Release);
}

pub(super) fn disable() {
    AVAILABLE.store(false, Ordering::Release);
    VENUS_AVAILABLE.store(false, Ordering::Release);
    for index in 0..CLIENTS {
        slot(index, |s| {
            if matches!(s.state, State::Pending | State::Busy) {
                s.reply(abi::DEVICE_LOST, &[]);
            }
        });
    }
}

pub(crate) fn open<'a>() -> Result<Arc<Mutex<dyn VfsFile + 'a>>, ()> {
    open_backend(Backend::Virgl)
}

pub(crate) fn open_venus<'a>() -> Result<Arc<Mutex<dyn VfsFile + 'a>>, ()> {
    open_backend(Backend::Venus)
}

fn open_backend<'a>(backend: Backend) -> Result<Arc<Mutex<dyn VfsFile + 'a>>, ()> {
    if !backend.available() {
        return Err(());
    }
    for index in 0..CLIENTS {
        let claimed = slot(index, |s| {
            if s.state == State::Free {
                s.backend = backend;
                s.state = State::Idle;
                true
            } else {
                false
            }
        });
        if claimed {
            return Ok(Arc::new(Mutex::new(File(index))));
        }
    }
    Err(())
}

struct File(usize);

impl Drop for File {
    fn drop(&mut self) {
        slot(self.0, |s| s.state = State::Closing);
    }
}

impl VfsFile for File {
    fn size(&mut self) -> usize {
        slot(self.0, |s| {
            if s.state == State::Reply {
                s.end - s.pos
            } else {
                0
            }
        })
    }

    fn read(&mut self, out: &mut [u8]) -> usize {
        slot(self.0, |s| {
            if s.state != State::Reply {
                return 0;
            }
            let n = out.len().min(s.end - s.pos);
            out[..n].copy_from_slice(&s.data[s.pos..s.pos + n]);
            s.pos += n;
            if s.pos == s.end {
                s.state = State::Idle;
            }
            n
        })
    }

    fn write(&mut self, bytes: &[u8]) -> usize {
        slot(self.0, |s| {
            if s.state != State::Idle {
                return 0;
            }
            let Some(head) = abi::Header::decode_as(s.backend.magic(), bytes) else {
                s.head = abi::Header {
                    op: 0,
                    status: 0,
                    tag: 0,
                    len: 0,
                };
                s.reply(abi::INVALID, &[]);
                return bytes.len();
            };
            s.head = head;
            if head.status != 0 || bytes.len() != abi::HEADER + head.len {
                s.reply(abi::INVALID, &[]);
            } else if !s.backend.available() {
                s.reply(abi::DEVICE_LOST, &[]);
            } else {
                s.data[..head.len].copy_from_slice(&bytes[abi::HEADER..]);
                s.state = State::Pending;
            }
            bytes.len()
        })
    }

    fn seek(&mut self, _: SeekFrom) -> usize {
        usize::MAX
    }
}

#[derive(Default)]
pub(super) struct Worker {
    clients: [Client; CLIENTS],
    next: usize,
}

#[derive(Default)]
struct Client {
    context: bool,
    venus: Option<venus_user::Session>,
    resources: [Option<Resource>; RESOURCES],
}

struct Resource {
    id: u32,
    width: u32,
    height: u32,
    bpp: u32,
    storage: DmaBuffer,
    created: bool,
    backing: bool,
    attached: bool,
}

#[derive(Clone, Copy)]
struct Region {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

enum Failure {
    Client(u16),
    Device(Error),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Device(error)
    }
}

type ResultBody = Result<usize, Failure>;

impl Worker {
    pub(super) fn poll(&mut self, gpu: &mut Gpu) -> Result<(), Error> {
        if !available() && !venus_available() {
            return Ok(());
        }
        let mut request = [0; abi::MAX_PAYLOAD];
        for _ in 0..CLIENTS {
            let index = self.next;
            self.next = (self.next + 1) % CLIENTS;
            let (state, backend, head) = slot(index, |s| {
                let state = s.state;
                if state == State::Pending {
                    request[..s.head.len].copy_from_slice(&s.data[..s.head.len]);
                    s.state = State::Busy;
                }
                (state, s.backend, s.head)
            });
            let id = match backend {
                Backend::Virgl => FIRST_CONTEXT + index as u32,
                Backend::Venus => 0x200 + index as u32,
            };
            let client = &mut self.clients[index];
            if state == State::Closing {
                if backend == Backend::Venus {
                    if let Some(session) = client.venus.as_mut() {
                        session.close(gpu)?;
                    }
                    client.venus = None;
                } else {
                    client.close(gpu, id)?;
                }
                slot(index, |s| s.state = State::Free);
                break;
            }
            if state == State::Pending {
                let mut output = [0; abi::MAX_PAYLOAD];
                let result = if backend == Backend::Venus {
                    client.venus_request(gpu, id, index, head.op, &request[..head.len], &mut output)
                } else {
                    client.request(gpu, id, head.op, &request[..head.len], &mut output)
                };
                let (status, len) = match result {
                    Ok(len) if len <= output.len() => (abi::OK, len),
                    Ok(_) => return Err(Error::Queue),
                    Err(Failure::Client(status)) => (status, 0),
                    Err(Failure::Device(error)) => return Err(error),
                };
                slot(index, |s| {
                    if s.state == State::Busy {
                        s.reply(status, &output[..len]);
                    }
                });
                break;
            }
        }
        Ok(())
    }
}

impl Client {
    fn venus_request(
        &mut self,
        gpu: &mut Gpu,
        context: u32,
        slot: usize,
        op: u16,
        body: &[u8],
        reply: &mut [u8],
    ) -> ResultBody {
        use venus_user::CallError;
        match op {
            abi::venus::OPEN if body.is_empty() => {
                if self.venus.is_some() {
                    return Err(Failure::Client(abi::STATE));
                }
                self.venus = Some(match venus_user::Session::open(gpu, context, slot) {
                    Ok(session) => session,
                    Err(Error::Response { .. } | Error::Venus(_)) => {
                        return Err(Failure::Client(abi::HOST_REJECTED));
                    }
                    Err(error) => return Err(Failure::Device(error)),
                });
                Ok(0)
            }
            abi::venus::CLOSE if body.is_empty() => {
                if let Some(session) = self.venus.as_mut() {
                    session.close(gpu)?;
                }
                self.venus = None;
                Ok(0)
            }
            abi::venus::CALL => self
                .venus
                .as_mut()
                .ok_or(Failure::Client(abi::STATE))?
                .call(gpu, body, reply)
                .map_err(|error| match error {
                    CallError::Invalid => Failure::Client(abi::INVALID),
                    CallError::Status(status) => Failure::Client(status),
                    CallError::Rejected
                    | CallError::Transport(Error::Response { .. } | Error::Venus(_)) => {
                        Failure::Client(abi::HOST_REJECTED)
                    }
                    CallError::Transport(error) => Failure::Device(error),
                }),
            _ => Err(Failure::Client(abi::INVALID)),
        }
    }

    fn request(
        &mut self,
        gpu: &mut Gpu,
        ctx: u32,
        op: u16,
        body: &[u8],
        reply: &mut [u8],
    ) -> ResultBody {
        if op == abi::GET_CAPSET && body.is_empty() {
            let (id, version) = gpu.virgl.ok_or(Failure::Client(abi::DEVICE_LOST))?;
            let mut query = [0; 8];
            put_u32(&mut query, 0, id);
            put_u32(&mut query, 4, version);
            let caps = gpu.control(
                virgl::GET_CAPSET,
                &query,
                HEADER + reply.len() - 8,
                virgl::OK_CAPSET,
            )?;
            reply[..8].copy_from_slice(&query);
            reply[8..8 + caps.len() - HEADER].copy_from_slice(&caps[HEADER..]);
            return Ok(8 + caps.len() - HEADER);
        }
        if op == abi::CREATE_CONTEXT && body.is_empty() {
            if self.context {
                return Err(Failure::Client(abi::STATE));
            }
            let mut create = [0; 72];
            let name = b"DoglinkOS VirGL client";
            put_u32(&mut create, 0, name.len() as u32);
            create[8..8 + name.len()].copy_from_slice(name);
            command(gpu, ctx, virgl::CTX_CREATE, &create)?;
            self.context = true;
            return Ok(0);
        }
        if !self.context {
            return Err(Failure::Client(abi::STATE));
        }
        match op {
            abi::DESTROY_CONTEXT if body.is_empty() => self.close(gpu, ctx)?,
            abi::CREATE_RESOURCE if body.len() == 12 => {
                let id = self.create(
                    gpu,
                    ctx,
                    get_u32(body, 0),
                    get_u32(body, 4),
                    get_u32(body, 8),
                )?;
                put_u32(reply, 0, id);
                return Ok(4);
            }
            abi::DESTROY_RESOURCE if body.len() == 4 => {
                let index = self.find(get_u32(body, 0))?;
                self.release(gpu, ctx, index)?;
            }
            abi::SUBMIT if valid_stream(body) => {
                let mut payload = [0; abi::MAX_PAYLOAD + 8];
                put_u32(&mut payload, 0, body.len() as u32);
                payload[8..8 + body.len()].copy_from_slice(body);
                let res = command(gpu, ctx, virgl::SUBMIT_3D, &payload[..8 + body.len()]);
                if matches!(res, Err(Error::Response { .. })) {
                    return Err(Failure::Client(abi::HOST_REJECTED));
                }
                res?;
            }
            abi::UPLOAD | abi::READBACK if body.len() >= 20 => {
                let index = self.find(get_u32(body, 0))?;
                let resource = self.resources[index].as_ref().unwrap();
                let region = Region {
                    x: get_u32(body, 4),
                    y: get_u32(body, 8),
                    w: get_u32(body, 12),
                    h: get_u32(body, 16),
                };
                let (offset, row, stride) = resource
                    .layout(region)
                    .ok_or(Failure::Client(abi::INVALID))?;
                let len = row * region.h as usize;
                if op == abi::UPLOAD && len == body.len() - 20 {
                    for line in 0..region.h as usize {
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                body.as_ptr().add(20 + line * row),
                                resource.storage.as_ptr().add(offset + line * stride),
                                row,
                            );
                        }
                    }
                    resource.transfer(gpu, ctx, region, offset, TO_HOST_3D)?;
                } else if op == abi::READBACK && body.len() == 20 && len <= reply.len() {
                    // A failed host copy must not expose stale contents already in the backing.
                    for line in 0..region.h as usize {
                        unsafe {
                            resource
                                .storage
                                .as_ptr()
                                .add(offset + line * stride)
                                .write_bytes(0, row)
                        };
                    }
                    resource.transfer(gpu, ctx, region, offset, virgl::FROM_HOST_3D)?;
                    for line in 0..region.h as usize {
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                resource.storage.as_ptr().add(offset + line * stride),
                                reply.as_mut_ptr().add(line * row),
                                row,
                            );
                        }
                    }
                    return Ok(len);
                } else {
                    return Err(Failure::Client(abi::INVALID));
                }
            }
            _ => return Err(Failure::Client(abi::INVALID)),
        }
        Ok(0)
    }

    fn find(&self, id: u32) -> Result<usize, Failure> {
        self.resources
            .iter()
            .position(|r| r.as_ref().is_some_and(|r| r.id == id))
            .ok_or(Failure::Client(abi::NOT_FOUND))
    }

    fn create(
        &mut self,
        gpu: &mut Gpu,
        ctx: u32,
        kind: u32,
        w: u32,
        h: u32,
    ) -> Result<u32, Failure> {
        let (target, format, bind, bpp) = match kind {
            abi::BGRA8_TEXTURE
                if (1..=abi::MAX_TEXTURE_EDGE).contains(&w)
                    && (1..=abi::MAX_TEXTURE_EDGE).contains(&h) =>
            {
                (TEXTURE_2D, B8G8R8A8, RENDER_TARGET | SAMPLER_VIEW, 4)
            }
            abi::VERTEX_BUFFER if (1..=abi::MAX_BUFFER_BYTES).contains(&w) && h == 1 => {
                (0, 64, VERTEX_BUFFER, 1)
            }
            _ => return Err(Failure::Client(abi::INVALID)),
        };
        let index = self
            .resources
            .iter()
            .position(Option::is_none)
            .ok_or(Failure::Client(abi::NO_SPACE))?;
        let id = FIRST_RESOURCE + (ctx - FIRST_CONTEXT) * RESOURCES as u32 + index as u32;
        let len = w * h * bpp;
        let storage = without_interrupts(|| DmaBuffer::new(len as usize, PAGE_SIZE))
            .map_err(|_| Failure::Client(abi::NO_SPACE))?;
        let addr = storage.physical_address();
        self.resources[index] = Some(Resource {
            id,
            width: w,
            height: h,
            bpp,
            storage,
            created: false,
            backing: false,
            attached: false,
        });
        let resource = self.resources[index].as_mut().unwrap();
        let mut create = [0; 48];
        for (index, word) in [id, target, format, bind, w, h, 1, 1]
            .into_iter()
            .enumerate()
        {
            put_u32(&mut create, index * 4, word);
        }
        let result = (|| {
            command(gpu, ctx, virgl::CREATE_3D, &create)?;
            resource.created = true;
            gpu.attach_backing(id, len, addr)?;
            resource.backing = true;
            command(gpu, ctx, virgl::CTX_ATTACH, &resource_id(id))?;
            resource.attached = true;
            Ok(())
        })();
        match result {
            Ok(()) => Ok(id),
            Err(Error::Response { .. }) => {
                self.release(gpu, ctx, index)?;
                Err(Failure::Client(abi::HOST_REJECTED))
            }
            Err(error) => Err(error.into()),
        }
    }

    fn release(&mut self, gpu: &mut Gpu, ctx: u32, index: usize) -> Result<(), Error> {
        if let Some(resource) = self.resources[index].as_mut() {
            let id = resource_id(resource.id);
            if resource.attached {
                command(gpu, ctx, virgl::CTX_DETACH, &id)?;
                resource.attached = false;
            }
            if resource.backing {
                gpu.command(virgl::DETACH_BACKING, &id)?;
                resource.backing = false;
            }
            if resource.created {
                gpu.command(virgl::RESOURCE_UNREF, &id)?;
            }
            without_interrupts(|| drop(self.resources[index].take()));
        }
        Ok(())
    }

    fn close(&mut self, gpu: &mut Gpu, ctx: u32) -> Result<(), Error> {
        for index in 0..RESOURCES {
            self.release(gpu, ctx, index)?;
        }
        if self.context {
            command(gpu, ctx, virgl::CTX_DESTROY, &[])?;
            self.context = false;
        }
        Ok(())
    }
}

impl Resource {
    fn layout(&self, rect: Region) -> Option<(usize, usize, usize)> {
        if rect.w == 0
            || rect.h == 0
            || rect.x.checked_add(rect.w)? > self.width
            || rect.y.checked_add(rect.h)? > self.height
        {
            return None;
        }
        let stride = self.width * self.bpp;
        let offset = rect.y * stride + rect.x * self.bpp;
        Some((
            offset as usize,
            (rect.w * self.bpp) as usize,
            stride as usize,
        ))
    }

    fn transfer(
        &self,
        gpu: &mut Gpu,
        ctx: u32,
        rect: Region,
        offset: usize,
        op: u32,
    ) -> Result<(), Error> {
        let mut request = [0; 48];
        for (i, v) in [rect.x, rect.y, 0, rect.w, rect.h, 1]
            .into_iter()
            .enumerate()
        {
            put_u32(&mut request, i * 4, v);
        }
        request[24..32].copy_from_slice(&(offset as u64).to_le_bytes());
        put_u32(&mut request, 32, self.id);
        if self.bpp != 1 {
            put_u32(&mut request, 40, self.width * self.bpp);
            put_u32(&mut request, 44, self.width * self.height * self.bpp);
        }
        command(gpu, ctx, op, &request)
    }
}

fn valid_stream(mut body: &[u8]) -> bool {
    if body.is_empty() || body.len() % 4 != 0 {
        return false;
    }
    while !body.is_empty() {
        let words = ((get_u32(body, 0) >> 16) as usize) + 1;
        let Some(rest) = body.get(words * 4..) else {
            return false;
        };
        body = rest;
    }
    true
}

fn command(gpu: &mut Gpu, ctx: u32, op: u32, request: &[u8]) -> Result<(), Error> {
    gpu.control_in_context(ctx, op, request, HEADER, OK_NODATA)?;
    Ok(())
}

fn resource_id(id: u32) -> [u8; 8] {
    let mut payload = [0; 8];
    put_u32(&mut payload, 0, id);
    payload
}
