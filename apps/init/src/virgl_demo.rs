use dlos_app_rt::{
    println, sys_info,
    virgl::{Device, Error, abi},
};

const EDGE: usize = 24;
const BLUE: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const CREATE_OBJECT: u8 = 1;
const BIND_OBJECT: u8 = 2;
const SET_VIEWPORT: u8 = 4;
const SET_FRAMEBUFFER: u8 = 5;
const SET_VERTEX_BUFFERS: u8 = 6;
const CLEAR: u8 = 7;
const DRAW_VBO: u8 = 8;
const BIND_SHADER: u8 = 31;
const BLEND: u8 = 1;
const RASTERIZER: u8 = 2;
const DSA: u8 = 3;
const SHADER: u8 = 4;
const VERTEX_ELEMENTS: u8 = 5;
const SURFACE: u8 = 8;
const BGRA8: u32 = 1;
const FLOAT4: u32 = 31;

struct Stream {
    bytes: [u8; abi::MAX_PAYLOAD],
    used: usize,
}

impl Stream {
    fn new() -> Self {
        Self {
            bytes: [0; abi::MAX_PAYLOAD],
            used: 0,
        }
    }

    fn word(&mut self, value: u32) {
        self.bytes[self.used..self.used + 4].copy_from_slice(&value.to_le_bytes());
        self.used += 4;
    }

    fn header(&mut self, op: u8, object: u8, words: usize) {
        self.word(u32::from(op) | (u32::from(object) << 8) | ((words as u32) << 16));
    }

    fn cmd(&mut self, op: u8, object: u8, words: &[u32]) {
        self.header(op, object, words.len());
        for &word in words {
            self.word(word);
        }
    }

    fn shader(&mut self, handle: u32, stage: u32, source: &[u8]) {
        let bytes = source.len() + 1;
        let padded = bytes.next_multiple_of(4);
        self.header(CREATE_OBJECT, SHADER, 5 + padded / 4);
        for word in [handle, stage, bytes as u32, 256, 0] {
            self.word(word);
        }
        self.bytes[self.used..self.used + source.len()].copy_from_slice(source);
        self.used += padded;
        self.cmd(BIND_SHADER, 0, &[handle, stage]);
    }

    fn bind(&mut self, object: u8, words: &[u32]) {
        self.cmd(CREATE_OBJECT, object, words);
        self.cmd(BIND_OBJECT, object, &words[..1]);
    }

    fn bytes(&self) -> &[u8] {
        &self.bytes[..self.used]
    }
}

fn words<const N: usize>(values: [u32; N], out: &mut [u8]) {
    for (bytes, value) in out.chunks_exact_mut(4).zip(values) {
        bytes.copy_from_slice(&value.to_le_bytes());
    }
}

fn render(stage: &mut &'static str) -> Result<(u32, u32), Error> {
    let mut device = Device::open()?;
    *stage = "capset query";
    let mut caps = [0; abi::MAX_PAYLOAD];
    if device.request(abi::GET_CAPSET, &[], &mut caps)? <= 8 {
        return Err(Error::Protocol);
    }
    let capset = u32::from_le_bytes(caps[..4].try_into().unwrap());
    let version = u32::from_le_bytes(caps[4..8].try_into().unwrap());
    if !matches!(capset, 1 | 2) || version == 0 {
        return Err(Error::Protocol);
    }
    *stage = "context creation";
    device.request(abi::CREATE_CONTEXT, &[], &mut [])?;

    *stage = "resource creation";
    let mut request = [0; 12];
    let mut id = [0; 4];
    words([abi::BGRA8_TEXTURE, EDGE as u32, EDGE as u32], &mut request);
    if device.request(abi::CREATE_RESOURCE, &request, &mut id)? != 4 {
        return Err(Error::Protocol);
    }
    let texture = u32::from_le_bytes(id);
    words([abi::VERTEX_BUFFER, 48, 1], &mut request);
    if device.request(abi::CREATE_RESOURCE, &request, &mut id)? != 4 {
        return Err(Error::Protocol);
    }
    let vertices = u32::from_le_bytes(id);

    *stage = "vertex upload";
    let mut upload = [0; 20 + 48];
    words([vertices, 0, 0, 48, 1], &mut upload);
    words(
        [
            (-0.75f32).to_bits(),
            (-0.75f32).to_bits(),
            0,
            1f32.to_bits(),
            0.75f32.to_bits(),
            (-0.75f32).to_bits(),
            0,
            1f32.to_bits(),
            0,
            0.75f32.to_bits(),
            0,
            1f32.to_bits(),
        ],
        &mut upload[20..],
    );
    device.request(abi::UPLOAD, &upload, &mut [])?;

    *stage = "request validation";
    if device.request(abi::SUBMIT, &[1, 0, 2, 0], &mut []) != Err(Error::Rejected(abi::INVALID)) {
        return Err(Error::Protocol);
    }
    let mut area = [0; 20];
    words([texture, 0, 0, EDGE as u32, EDGE as u32], &mut area);
    {
        let mut other = Device::open()?;
        other.request(abi::CREATE_CONTEXT, &[], &mut [])?;
        let mut pixel = [0; 4];
        if other.request(abi::READBACK, &area, &mut pixel) != Err(Error::Rejected(abi::NOT_FOUND)) {
            return Err(Error::Protocol);
        }
        let mut private = [0; 12];
        words([abi::VERTEX_BUFFER, 16, 1], &mut private);
        if other.request(abi::CREATE_RESOURCE, &private, &mut pixel)? != 4 {
            return Err(Error::Protocol);
        }
    }

    *stage = "triangle submission";
    let mut stream = Stream::new();
    let mut blend = [0; 11];
    blend[0] = 1;
    blend[3] = 15 << 27;
    stream.bind(BLEND, &blend);
    stream.bind(RASTERIZER, &[2, 1 << 1, 1f32.to_bits(), 0, 0, 0, 0, 0, 0]);
    stream.bind(DSA, &[3, 0, 0, 0, 0]);
    stream.cmd(CREATE_OBJECT, SURFACE, &[4, texture, BGRA8, 0, 0]);
    stream.cmd(SET_FRAMEBUFFER, 0, &[1, 0, 4]);
    let scale = ((EDGE / 2) as f32).to_bits();
    stream.cmd(
        SET_VIEWPORT,
        0,
        &[0, scale, scale, 1f32.to_bits(), scale, scale, 0],
    );
    stream.cmd(
        CLEAR,
        0,
        &[1 << 2, 0, 0, 1f32.to_bits(), 1f32.to_bits(), 0, 0, 0],
    );
    stream.shader(
        5,
        0,
        b"VERT\nDCL IN[0]\nDCL OUT[0], POSITION\nMOV OUT[0], IN[0]\nEND\n",
    );
    stream.shader(
        6,
        1,
        b"FRAG\nDCL OUT[0], COLOR\nIMM[0] FLT32 {0.0, 1.0, 0.0, 1.0}\nMOV OUT[0], IMM[0]\nEND\n",
    );
    stream.bind(VERTEX_ELEMENTS, &[7, 0, 0, 0, FLOAT4]);
    stream.cmd(SET_VERTEX_BUFFERS, 0, &[16, 0, vertices]);
    stream.cmd(DRAW_VBO, 0, &[0, 3, 4, 0, 1, 0, 0, 0, 0, 0, 2, 0]);
    device.request(abi::SUBMIT, stream.bytes(), &mut [])?;

    *stage = "pixel readback";
    let mut pixels = [0; EDGE * EDGE * 4];
    if device.request(abi::READBACK, &area, &mut pixels)? != pixels.len() {
        return Err(Error::Protocol);
    }
    let center = ((EDGE / 2) * EDGE + EDGE / 2) * 4;
    let green = pixels.chunks_exact(4).filter(|px| *px == GREEN).count();
    if pixels[..4] != BLUE || pixels[center..center + 4] != GREEN || !(100..=250).contains(&green) {
        println!(
            "virgl-demo: corner={:?}, center={:?}, green={green}",
            &pixels[..4],
            &pixels[center..center + 4]
        );
        return Err(Error::Protocol);
    }
    *stage = "partial readback";
    let mut center_area = [0; 20];
    words(
        [texture, (EDGE / 2) as u32, (EDGE / 2) as u32, 1, 1],
        &mut center_area,
    );
    let mut center_pixel = [0; 4];
    if device.request(abi::READBACK, &center_area, &mut center_pixel)? != 4 || center_pixel != GREEN
    {
        return Err(Error::Protocol);
    }
    *stage = "partial texture upload and readback";
    let mut texel = [0; 24];
    texel[..20].copy_from_slice(&center_area);
    texel[20..].copy_from_slice(&[0, 0, 255, 255]);
    device.request(abi::UPLOAD, &texel, &mut [])?;
    if device.request(abi::READBACK, &center_area, &mut center_pixel)? != 4
        || center_pixel != texel[20..]
    {
        return Err(Error::Protocol);
    }
    *stage = "resource cleanup";
    device.request(abi::DESTROY_RESOURCE, &vertices.to_le_bytes(), &mut [])?;
    device.request(abi::DESTROY_CONTEXT, &[], &mut [])?;
    draw(&pixels);
    Ok((capset, version))
}

fn draw(pixels: &[u8]) {
    let width = sys_info(6).unwrap_or(0);
    let height = sys_info(7).unwrap_or(0);
    let ptr = sys_info(8).unwrap_or(0);
    let pitch = sys_info(9).unwrap_or(0);
    let scale = 6;
    if width < EDGE * scale || height < EDGE * scale || ptr == 0 {
        return;
    }
    for y in 0..EDGE * scale {
        for x in 0..EDGE * scale {
            let at = ((EDGE - 1 - y / scale) * EDGE + x / scale) * 4;
            let color = u32::from_le_bytes(pixels[at..at + 4].try_into().unwrap()) & 0x00ff_ffff;
            unsafe { ((ptr + y * pitch + x * 4) as *mut u32).write_volatile(color) };
        }
    }
}

pub fn run() {
    let mut stage = "device open";
    match render(&mut stage) {
        Ok((id, version)) => {
            println!("virgl-demo: triangle readback passed (capset {id}, version {version})")
        }
        Err(Error::Unavailable) => println!("virgl-demo: /dev/virgl unavailable"),
        Err(error) => println!("virgl-demo: FAILED during {stage}: {error:?}"),
    }
}
