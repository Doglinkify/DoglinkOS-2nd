use crate::virgl::{Device, Error, abi};

pub(super) const MAX_VERTICES: usize = 90;
const STRIDE: usize = 32;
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
const PIPE_CLEAR_COLOR0: u32 = 1 << 2;
const PIPE_PRIM_TRIANGLES: u32 = 4;

struct Stream {
    data: [u8; 768],
    size: usize,
}

impl Stream {
    fn new() -> Self {
        Self {
            data: [0; 768],
            size: 0,
        }
    }

    fn word(&mut self, word: u32) {
        self.data[self.size..self.size + 4].copy_from_slice(&word.to_le_bytes());
        self.size += 4;
    }

    fn header(&mut self, op: u8, obj: u8, words: usize) {
        self.word(op as u32 | ((obj as u32) << 8) | ((words as u32) << 16));
    }

    fn cmd(&mut self, op: u8, obj: u8, args: &[u32]) {
        self.header(op, obj, args.len());
        for &arg in args {
            self.word(arg);
        }
    }

    fn bind(&mut self, obj: u8, args: &[u32]) {
        self.cmd(CREATE_OBJECT, obj, args);
        self.cmd(BIND_OBJECT, obj, &args[..1]);
    }

    fn shader(&mut self, handle: u32, stage: u32, source: &[u8]) {
        let size = source.len() + 1;
        let padded = size.next_multiple_of(4);
        self.header(CREATE_OBJECT, SHADER, 5 + padded / 4);
        for word in [handle, stage, size as u32, 256, 0] {
            self.word(word);
        }
        self.data[self.size..self.size + source.len()].copy_from_slice(source);
        self.size += padded;
        self.cmd(BIND_SHADER, 0, &[handle, stage]);
    }

    fn submit(&self, dev: &mut Device) -> Result<(), Error> {
        dev.request(abi::SUBMIT, &self.data[..self.size], &mut [])?;
        Ok(())
    }
}

fn encode(input: &[u32], out: &mut [u8]) {
    for (&word, bytes) in input.iter().zip(out.chunks_exact_mut(4)) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
}

fn resource(dev: &mut Device, kind: u32, width: u32, height: u32) -> Result<u32, Error> {
    let mut input = [0; 12];
    encode(&[kind, width, height], &mut input);
    let mut id = [0; 4];
    if dev.request(abi::CREATE_RESOURCE, &input, &mut id)? != id.len() {
        return Err(Error::Protocol);
    }
    Ok(u32::from_le_bytes(id))
}

pub(super) struct Backend {
    dev: Device,
    texture: u32,
    vbo: u32,
    pub(super) width: u32,
    pub(super) height: u32,
}

impl Backend {
    pub(super) fn new(width: u32, height: u32) -> Result<Self, Error> {
        let mut dev = Device::open()?;
        dev.request(abi::CREATE_CONTEXT, &[], &mut [])?;
        let texture = resource(&mut dev, abi::BGRA8_TEXTURE, width, height)?;
        let vbo = resource(
            &mut dev,
            abi::VERTEX_BUFFER,
            (MAX_VERTICES * STRIDE) as u32,
            1,
        )?;
        let mut stream = Stream::new();
        let mut blend = [0; 11];
        blend[0] = 1;
        blend[3] = 15 << 27;
        stream.bind(BLEND, &blend);
        stream.bind(RASTERIZER, &[2, 1 << 1, 1f32.to_bits(), 0, 0, 0, 0, 0, 0]);
        stream.bind(DSA, &[3, 0, 0, 0, 0]);
        stream.cmd(CREATE_OBJECT, SURFACE, &[4, texture, BGRA8, 0, 0]);
        stream.cmd(SET_FRAMEBUFFER, 0, &[1, 0, 4]);
        stream.shader(5, 0,
            b"VERT\nDCL IN[0]\nDCL IN[1]\nDCL OUT[0], POSITION\nDCL OUT[1], GENERIC[0]\nMOV OUT[0], IN[0]\nMOV OUT[1], IN[1]\nEND\n");
        stream.shader(6, 1,
            b"FRAG\nDCL IN[0], GENERIC[0], PERSPECTIVE\nDCL OUT[0], COLOR\nMOV OUT[0], IN[0]\nEND\n");
        stream.bind(VERTEX_ELEMENTS, &[7, 0, 0, 0, FLOAT4, 16, 0, 0, FLOAT4]);
        stream.cmd(SET_VERTEX_BUFFERS, 0, &[STRIDE as u32, 0, vbo]);
        stream.submit(&mut dev)?;
        Ok(Self {
            dev,
            texture,
            vbo,
            width,
            height,
        })
    }

    pub(super) fn close(&mut self) {
        let _ = self.dev.request(abi::DESTROY_CONTEXT, &[], &mut []);
    }

    pub(super) fn clear(&mut self, rgba: [f32; 4]) -> Result<(), Error> {
        let [r, g, b, a] = rgba.map(f32::to_bits);
        let mut stream = Stream::new();
        stream.cmd(CLEAR, 0, &[PIPE_CLEAR_COLOR0, r, g, b, a, 0, 0, 0]);
        stream.submit(&mut self.dev)
    }

    pub(super) fn draw(&mut self, viewport: [i32; 4], vertices: &[[f32; 8]]) -> Result<(), Error> {
        let [x, y, width, height] = viewport.map(|n| n as f32);
        let size = vertices.len() * STRIDE;
        let mut upload = [0; 20 + MAX_VERTICES * STRIDE];
        encode(&[self.vbo, 0, 0, size as u32, 1], &mut upload[..20]);
        for (bytes, &value) in upload[20..20 + size]
            .chunks_exact_mut(4)
            .zip(vertices.iter().flatten())
        {
            bytes.copy_from_slice(&value.to_le_bytes());
        }
        self.dev
            .request(abi::UPLOAD, &upload[..20 + size], &mut [])?;
        let mut stream = Stream::new();
        let sx = width / 2.0;
        let sy = height / 2.0;
        let [sx, sy, sz, tx, ty, tz] = [sx, sy, 0.5, x + sx, y + sy, 0.5].map(f32::to_bits);
        stream.cmd(SET_VIEWPORT, 0, &[0, sx, sy, sz, tx, ty, tz]);
        let count = vertices.len() as u32;
        stream.cmd(
            DRAW_VBO,
            0,
            &[
                0,
                count,
                PIPE_PRIM_TRIANGLES,
                0,
                1,
                0,
                0,
                0,
                0,
                0,
                count - 1,
                0,
            ],
        );
        stream.submit(&mut self.dev)
    }

    pub(super) fn read(
        &mut self,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        out: &mut [u8],
    ) -> Result<(), Error> {
        let stride = w as usize * 4;
        let span = abi::MAX_PAYLOAD / stride;
        let mut region = [0; 20];
        let mut row = 0;
        while row < h as usize {
            let rows = span.min(h as usize - row);
            let dst = &mut out[row * stride..(row + rows) * stride];
            encode(
                &[self.texture, x, y + row as u32, w, rows as u32],
                &mut region,
            );
            if self.dev.request(abi::READBACK, &region, dst)? != dst.len() {
                return Err(Error::Protocol);
            }
            for pixel in dst.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            row += rows;
        }
        Ok(())
    }
}
