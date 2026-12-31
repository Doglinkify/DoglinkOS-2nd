use limine::framebuffer::Framebuffer as LimineFrameBuffer;
use limine::request::FramebufferRequest;
use os_terminal::{DrawTarget, Rgb};

#[used]
#[unsafe(link_section = ".requests")]
pub static FRAMEBUFFER_REQUEST: FramebufferRequest = FramebufferRequest::new();

#[derive(Clone, Copy)]
pub struct FrameBuffer {
    pub width: usize,
    pub height: usize,
    pub addr: usize,
    pub pitch: usize,
}

impl FrameBuffer {
    pub const fn null() -> FrameBuffer {
        FrameBuffer {
            width: 0,
            height: 0,
            addr: 0,
            pitch: 0,
        }
    }

    pub fn from_limine(fb: &LimineFrameBuffer) -> FrameBuffer {
        FrameBuffer {
            width: fb.width as usize,
            height: fb.height as usize,
            addr: fb.address() as usize,
            pitch: fb.pitch as usize,
        }
    }
}

impl DrawTarget for FrameBuffer {
    fn size(&self) -> (usize, usize) {
        if self.addr == 0 {
            (640, 400)
        } else {
            (self.width, self.height)
        }
    }

    #[inline(always)]
    fn draw_pixel(&mut self, x: usize, y: usize, color: Rgb) {
        if self.addr != 0 && x < self.width && y < self.height {
            unsafe {
                (self.addr as *mut u8)
                    .add(y * self.pitch + x * 4)
                    .cast::<u32>()
                    .write_volatile(
                        ((color.0 as u32) << 16) | ((color.1 as u32) << 8) | color.2 as u32,
                    );
            }
        }
    }
}
