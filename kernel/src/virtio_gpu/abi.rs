//! DoglinkOS `/dev/virgl` v1 packet layout. All integers are little endian.

pub const MAGIC: [u8; 4] = *b"VGL1";
pub const DEVICE: &str = "/dev/virgl";
pub const HEADER: usize = 16;
pub const MAX_PAYLOAD: usize = 3072;
pub const MAX_PACKET: usize = HEADER + MAX_PAYLOAD;
pub const MAX_TEXTURE_EDGE: u32 = 256;
pub const MAX_BUFFER_BYTES: u32 = 65536;

pub const GET_CAPSET: u16 = 1;
pub const CREATE_CONTEXT: u16 = 2;
pub const DESTROY_CONTEXT: u16 = 3;
pub const CREATE_RESOURCE: u16 = 4;
pub const DESTROY_RESOURCE: u16 = 5;
pub const UPLOAD: u16 = 6;
pub const SUBMIT: u16 = 7;
pub const READBACK: u16 = 8;

pub const BGRA8_TEXTURE: u32 = 1;
pub const VERTEX_BUFFER: u32 = 2;

pub const OK: u16 = 0;
pub const INVALID: u16 = 1;
pub const STATE: u16 = 2;
pub const NO_SPACE: u16 = 3;
pub const HOST_REJECTED: u16 = 4;
pub const DEVICE_LOST: u16 = 5;
pub const NOT_FOUND: u16 = 6;

pub(crate) mod venus {
    pub const MAGIC: [u8; 4] = *b"VNV1";
    pub const DEVICE: &str = "/dev/venus";
    pub const OPEN: u16 = 1;
    pub const CLOSE: u16 = 2;
    pub const CALL: u16 = 3;
    pub const MAX_ARGS: usize = 12;
    pub const MAX_DEVICES: usize = 8;
    pub const MAX_FAMILIES: usize = 16;
    pub const MAX_QUERIES: u32 = 8;
    pub const FIRST_PHYSICAL: u32 = 0x10;

    pub const CREATE_INSTANCE: u32 = 0;
    pub const DESTROY_INSTANCE: u32 = 1;
    pub const ENUM_PHYSICAL: u32 = 2;
    pub const GET_QUEUE_FAMILIES: u32 = 7;
    pub const CREATE_DEVICE: u32 = 11;
    pub const DESTROY_DEVICE: u32 = 12;
    pub const GET_QUEUE: u32 = 155;
    pub const QUEUE_SUBMIT: u32 = 18;
    pub const CREATE_FENCE: u32 = 35;
    pub const DESTROY_FENCE: u32 = 36;
    pub const GET_FENCE_STATUS: u32 = 38;
    pub const CREATE_QUERY_POOL: u32 = 47;
    pub const DESTROY_QUERY_POOL: u32 = 48;
    pub const GET_QUERY_RESULTS: u32 = 49;
    pub const CREATE_COMMAND_POOL: u32 = 85;
    pub const DESTROY_COMMAND_POOL: u32 = 86;
    pub const ALLOCATE_COMMAND_BUFFER: u32 = 88;
    pub const FREE_COMMAND_BUFFER: u32 = 89;
    pub const BEGIN_COMMAND_BUFFER: u32 = 90;
    pub const END_COMMAND_BUFFER: u32 = 91;
    pub const RESET_COMMAND_BUFFER: u32 = 92;
    pub const RESET_QUERY_POOL: u32 = 129;
    pub const WRITE_TIMESTAMP: u32 = 130;
    pub const ENUM_INSTANCE_VERSION: u32 = 137;

    pub const MEMORY_PROPERTIES: u32 = 8;
    pub const ALLOCATE_MEMORY: u32 = 21;
    pub const FREE_MEMORY: u32 = 22;
    pub const BIND_BUFFER_MEMORY: u32 = 28;
    pub const BIND_IMAGE_MEMORY: u32 = 29;
    pub const BUFFER_REQUIREMENTS: u32 = 30;
    pub const IMAGE_REQUIREMENTS: u32 = 31;
    pub const CREATE_BUFFER: u32 = 50;
    pub const DESTROY_BUFFER: u32 = 51;
    pub const CREATE_IMAGE: u32 = 54;
    pub const DESTROY_IMAGE: u32 = 55;
    pub const COPY_IMAGE_TO_BUFFER: u32 = 116;
    pub const CLEAR_COLOR_IMAGE: u32 = 119;
    pub const PIPELINE_BARRIER: u32 = 126;
    pub const COPY_BUFFER: u32 = 112;
    pub const COPY_BUFFER_TO_IMAGE: u32 = 115;
    pub const FILL_BUFFER: u32 = 118;

    pub const DISPLAY_INFO: u32 = 0xff00_0001;
    pub const PRESENT_MAP: u32 = 0xff00_0002;
    pub const PRESENT_UNMAP: u32 = 0xff00_0003;
    pub const PRESENT: u32 = 0xff00_0004;
    pub const MAX_PRESENT_BYTES: u32 = 16 * 1024 * 1024;
    pub const MEMORY_PROPERTIES_REPLY: usize = 548;
}

#[derive(Clone, Copy)]
pub struct Header {
    pub op: u16,
    pub status: u16,
    pub tag: u32,
    pub len: usize,
}

impl Header {
    pub fn encode(self, out: &mut [u8; HEADER]) {
        self.encode_as(MAGIC, out);
    }

    pub(crate) fn encode_as(self, magic: [u8; 4], out: &mut [u8; HEADER]) {
        out[..4].copy_from_slice(&magic);
        out[4..6].copy_from_slice(&self.op.to_le_bytes());
        out[6..8].copy_from_slice(&self.status.to_le_bytes());
        out[8..12].copy_from_slice(&self.tag.to_le_bytes());
        out[12..16].copy_from_slice(&(self.len as u32).to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        Self::decode_as(MAGIC, bytes)
    }

    pub(crate) fn decode_as(magic: [u8; 4], bytes: &[u8]) -> Option<Self> {
        let head = bytes.get(..HEADER)?;
        if head[..4] != magic {
            return None;
        }
        let len = u32::from_le_bytes(head[12..16].try_into().unwrap()) as usize;
        if len > MAX_PAYLOAD {
            return None;
        }
        Some(Self {
            op: u16::from_le_bytes(head[4..6].try_into().unwrap()),
            status: u16::from_le_bytes(head[6..8].try_into().unwrap()),
            tag: u32::from_le_bytes(head[8..12].try_into().unwrap()),
            len,
        })
    }
}
