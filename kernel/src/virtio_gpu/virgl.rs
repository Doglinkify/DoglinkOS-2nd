use super::{B8G8R8A8, Error, Gpu, HEADER, OK_NODATA, alloc_pixels, get_u32, put_u32};

pub(super) const FEATURE: u32 = 1;
const GET_CAPSET_INFO: u32 = 0x0108;
pub(super) const GET_CAPSET: u32 = 0x0109;
pub(super) const RESOURCE_UNREF: u32 = 0x0102;
pub(super) const DETACH_BACKING: u32 = 0x0107;
pub(super) const CTX_CREATE: u32 = 0x0200;
pub(super) const CTX_DESTROY: u32 = 0x0201;
pub(super) const CTX_ATTACH: u32 = 0x0202;
pub(super) const CTX_DETACH: u32 = 0x0203;
pub(super) const CREATE_3D: u32 = 0x0204;
pub(super) const FROM_HOST_3D: u32 = 0x0206;
pub(super) const SUBMIT_3D: u32 = 0x0207;
const OK_CAPSET_INFO: u32 = 0x1102;
pub(super) const OK_CAPSET: u32 = 0x1103;
const TEST_CONTEXT: u32 = 1;
const TEST_RESOURCE: u32 = 3;
const EDGE: u32 = 16;
const VIRGL_TEXTURE_2D: u32 = 2;
const VIRGL_BIND_RENDER_TARGET: u32 = 1 << 1;
const VIRGL_CREATE_OBJECT: u32 = 1;
const VIRGL_SURFACE: u32 = 8;
const VIRGL_SET_FRAMEBUFFER: u32 = 5;
const VIRGL_CLEAR: u32 = 7;
const VIRGL_CLEAR_COLOR0: u32 = 1 << 2;

#[derive(Clone, Copy)]
pub(super) struct Capset {
    pub id: u32,
    pub version: u32,
    pub len: usize,
}

impl Gpu {
    pub(super) fn capset_info(&mut self, index: u32) -> Result<Capset, Error> {
        let mut query = [0; 8];
        put_u32(&mut query, 0, index);
        let info = self.control(GET_CAPSET_INFO, &query, HEADER + 16, OK_CAPSET_INFO)?;
        if info.len() != HEADER + 16 {
            return Err(Error::Queue);
        }
        Ok(Capset {
            id: get_u32(info, HEADER),
            version: get_u32(info, HEADER + 4),
            len: get_u32(info, HEADER + 8) as usize,
        })
    }

    pub(super) fn capset_payload(&mut self, capset: Capset) -> Result<&[u8], Error> {
        let mut query = [0; 8];
        put_u32(&mut query, 0, capset.id);
        put_u32(&mut query, 4, capset.version);
        let response = self.control(GET_CAPSET, &query, HEADER + capset.len, OK_CAPSET)?;
        if response.len() != HEADER + capset.len {
            return Err(Error::Queue);
        }
        Ok(&response[HEADER..])
    }

    fn virgl_capset(&mut self) -> Result<(u32, u32), Error> {
        let mut best = None;
        for index in 0..self.pci.capset_count().min(32) {
            let info = self.capset_info(index)?;
            if matches!(info.id, 1 | 2)
                && info.version != 0
                && (4..=3072).contains(&info.len)
                && best.is_none_or(|previous: Capset| info.id > previous.id)
            {
                best = Some(info);
            }
        }
        let capset = best.ok_or(Error::Virgl)?;
        if self.capset_payload(capset)?.iter().all(|&byte| byte == 0) {
            return Err(Error::Virgl);
        }
        Ok((capset.id, capset.version))
    }

    pub(super) fn virgl_selftest(&mut self) -> Result<(u32, u32), Error> {
        let capset = self.virgl_capset()?;
        let name = b"DoglinkOS VirGL self-test";
        let mut ctx = [0; 72];
        put_u32(&mut ctx, 0, name.len() as u32);
        ctx[8..8 + name.len()].copy_from_slice(name);
        self.test_context_command(CTX_CREATE, &ctx)?;

        let mut resource = [0; 48];
        for (index, value) in [
            TEST_RESOURCE,
            VIRGL_TEXTURE_2D,
            B8G8R8A8,
            VIRGL_BIND_RENDER_TARGET,
            EDGE,
            EDGE,
            1,
            1,
        ]
        .into_iter()
        .enumerate()
        {
            put_u32(&mut resource, index * 4, value);
        }
        self.test_context_command(CREATE_3D, &resource)?;
        let pixels = alloc_pixels(EDGE, EDGE)?;
        let address = pixels.physical_address();
        self.virgl_backing = Some(pixels);
        self.attach_backing(TEST_RESOURCE, EDGE * EDGE * 4, address)?;
        let mut resource_id = [0; 8];
        put_u32(&mut resource_id, 0, TEST_RESOURCE);
        self.test_context_command(CTX_ATTACH, &resource_id)?;

        let surface = 1;
        let words = [
            virgl_cmd(VIRGL_CREATE_OBJECT, VIRGL_SURFACE, 5),
            surface,
            TEST_RESOURCE,
            B8G8R8A8,
            0,
            0,
            virgl_cmd(VIRGL_SET_FRAMEBUFFER, 0, 3),
            1,
            0,
            surface,
            virgl_cmd(VIRGL_CLEAR, 0, 8),
            VIRGL_CLEAR_COLOR0,
            1f32.to_bits(),
            0,
            0,
            1f32.to_bits(),
            0,
            0,
            0,
        ];
        let mut submit = [0; 8 + 19 * 4];
        put_u32(&mut submit, 0, (words.len() * 4) as u32);
        for (index, word) in words.into_iter().enumerate() {
            put_u32(&mut submit, 8 + index * 4, word);
        }
        self.test_context_command(SUBMIT_3D, &submit)?;

        let mut transfer = [0; 48];
        put_u32(&mut transfer, 12, EDGE);
        put_u32(&mut transfer, 16, EDGE);
        put_u32(&mut transfer, 20, 1);
        put_u32(&mut transfer, 32, TEST_RESOURCE);
        put_u32(&mut transfer, 40, EDGE * 4);
        put_u32(&mut transfer, 44, EDGE * EDGE * 4);
        self.test_context_command(FROM_HOST_3D, &transfer)?;
        let image = self.virgl_backing.as_ref().ok_or(Error::Dma)?;
        let rendered = (0..(EDGE * EDGE) as usize).all(|index| unsafe {
            image.as_ptr().cast::<u32>().add(index).read_volatile() == 0xffff_0000
        });
        self.test_context_command(CTX_DETACH, &resource_id)?;
        self.command(DETACH_BACKING, &resource_id)?;
        self.command(RESOURCE_UNREF, &resource_id)?;
        self.test_context_command(CTX_DESTROY, &[])?;
        self.virgl_backing = None;
        if rendered {
            Ok(capset)
        } else {
            Err(Error::Virgl)
        }
    }

    fn test_context_command(&mut self, opcode: u32, request: &[u8]) -> Result<(), Error> {
        self.control_in_context(TEST_CONTEXT, opcode, request, HEADER, OK_NODATA)?;
        Ok(())
    }
}

const fn virgl_cmd(op: u32, object: u32, words: u32) -> u32 {
    op | (object << 8) | (words << 16)
}
