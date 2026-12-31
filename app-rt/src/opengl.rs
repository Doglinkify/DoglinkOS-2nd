//! Off-screen OpenGL fixed-function subset over the DoglinkOS VirGL device.

#![allow(non_snake_case)]

mod backend;

use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, Ordering},
};

use self::backend::{Backend, MAX_VERTICES};
use crate::virgl::{Error, abi};

pub const GL_COLOR_BUFFER_BIT: u32 = 0x4000;
pub const GL_TRIANGLES: u32 = 0x0004;
pub const GL_RGBA: u32 = 0x1908;
pub const GL_UNSIGNED_BYTE: u32 = 0x1401;
pub const GL_NO_ERROR: u32 = 0;
pub const GL_INVALID_ENUM: u32 = 0x0500;
pub const GL_INVALID_VALUE: u32 = 0x0501;
pub const GL_INVALID_OPERATION: u32 = 0x0502;
pub const GL_OUT_OF_MEMORY: u32 = 0x0505;

struct Context {
    gpu: Backend,
    clear: [f32; 4],
    color: [f32; 4],
    viewport: [i32; 4],
    vertices: [[f32; 8]; MAX_VERTICES],
    count: usize,
    drawing: bool,
    overflow: bool,
}

struct State {
    current: Option<Context>,
    error: u32,
}

struct Current {
    taken: AtomicBool,
    state: UnsafeCell<State>,
}

unsafe impl Sync for Current {}

static CURRENT: Current = Current {
    taken: AtomicBool::new(false),
    state: UnsafeCell::new(State {
        current: None,
        error: GL_NO_ERROR,
    }),
};

struct Unlock;
impl Drop for Unlock {
    fn drop(&mut self) {
        CURRENT.taken.store(false, Ordering::Release);
    }
}

fn state<R>(busy: R, action: impl FnOnce(&mut State) -> R) -> R {
    if CURRENT
        .taken
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return busy;
    }
    let _unlock = Unlock;
    // A single owner can access process-local GL state, including while a device request waits.
    action(unsafe { &mut *CURRENT.state.get() })
}

impl State {
    fn record(&mut self, result: Result<(), u32>) {
        if let Err(error) = result
            && self.error == GL_NO_ERROR
        {
            self.error = error;
        }
    }
}

fn with_context(outside_begin: bool, action: impl FnOnce(&mut Context) -> Result<(), u32>) {
    state((), |state| {
        let result = match state.current.as_mut() {
            Some(ctx) if !outside_begin || !ctx.drawing => action(ctx),
            _ => Err(GL_INVALID_OPERATION),
        };
        state.record(result);
    });
}

fn gl_error(error: Error) -> u32 {
    match error {
        Error::Rejected(abi::NO_SPACE) => GL_OUT_OF_MEMORY,
        _ => GL_INVALID_OPERATION,
    }
}

/// Create the process's current off-screen context. Returns 0 on success,
/// -1 if unavailable, -2 for invalid dimensions, -3 if already current/busy,
/// or -4 if the renderer or transport rejects setup.
#[unsafe(no_mangle)]
pub extern "C" fn dlos_gl_create_context(width: i32, height: i32) -> i32 {
    if !(1..=abi::MAX_TEXTURE_EDGE as i32).contains(&width)
        || !(1..=abi::MAX_TEXTURE_EDGE as i32).contains(&height)
    {
        return -2;
    }
    state(-3, |state| {
        if state.current.is_some() {
            return -3;
        }
        match Backend::new(width as u32, height as u32) {
            Ok(gpu) => {
                state.current = Some(Context {
                    gpu,
                    clear: [0.0; 4],
                    color: [1.0; 4],
                    viewport: [0, 0, width, height],
                    vertices: [[0.0; 8]; MAX_VERTICES],
                    count: 0,
                    drawing: false,
                    overflow: false,
                });
                state.error = GL_NO_ERROR;
                0
            }
            Err(Error::Unavailable) => -1,
            Err(_) => -4,
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn dlos_gl_destroy_context() {
    state((), |state| {
        if let Some(mut ctx) = state.current.take() {
            ctx.gpu.close();
        }
        state.error = GL_NO_ERROR;
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn glGetError() -> u32 {
    state(GL_INVALID_OPERATION, |state| {
        if state.current.as_ref().is_some_and(|ctx| ctx.drawing) {
            state.record(Err(GL_INVALID_OPERATION));
            return GL_NO_ERROR;
        }
        core::mem::replace(&mut state.error, GL_NO_ERROR)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn glClearColor(r: f32, g: f32, b: f32, a: f32) {
    with_context(true, |ctx| {
        ctx.clear = [r, g, b, a].map(|c| c.clamp(0.0, 1.0));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn glClear(mask: u32) {
    const DEPTH_AND_STENCIL: u32 = 0x0100 | 0x0400;
    with_context(true, |ctx| {
        if mask & !(GL_COLOR_BUFFER_BIT | DEPTH_AND_STENCIL) != 0 {
            return Err(GL_INVALID_VALUE);
        }
        if mask & GL_COLOR_BUFFER_BIT != 0 {
            ctx.gpu.clear(ctx.clear).map_err(gl_error)?;
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn glViewport(x: i32, y: i32, width: i32, height: i32) {
    with_context(true, |ctx| {
        if width < 0 || height < 0 {
            return Err(GL_INVALID_VALUE);
        }
        let edge = abi::MAX_TEXTURE_EDGE as i32;
        ctx.viewport = [x, y, width.min(edge), height.min(edge)];
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn glBegin(mode: u32) {
    with_context(true, |ctx| {
        if mode != GL_TRIANGLES {
            return Err(GL_INVALID_ENUM);
        }
        ctx.count = 0;
        ctx.drawing = true;
        ctx.overflow = false;
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn glColor3f(r: f32, g: f32, b: f32) {
    glColor4f(r, g, b, 1.0);
}

#[unsafe(no_mangle)]
pub extern "C" fn glColor4f(r: f32, g: f32, b: f32, a: f32) {
    with_context(false, |ctx| {
        ctx.color = [r, g, b, a].map(|c| c.clamp(0.0, 1.0));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn glVertex2f(x: f32, y: f32) {
    glVertex3f(x, y, 0.0);
}

#[unsafe(no_mangle)]
pub extern "C" fn glVertex3f(x: f32, y: f32, z: f32) {
    with_context(false, |ctx| {
        if !ctx.drawing {
            return Err(GL_INVALID_OPERATION);
        }
        let Some(out) = ctx.vertices.get_mut(ctx.count) else {
            ctx.overflow = true;
            return Err(GL_OUT_OF_MEMORY);
        };
        let [r, g, b, a] = ctx.color;
        *out = [x, y, z, 1.0, r, g, b, a];
        ctx.count += 1;
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn glEnd() {
    with_context(false, |ctx| {
        if !ctx.drawing {
            return Err(GL_INVALID_OPERATION);
        }
        ctx.drawing = false;
        let count = ctx.count - ctx.count % 3;
        if count != 0 && !ctx.overflow && ctx.viewport[2] != 0 && ctx.viewport[3] != 0 {
            ctx.gpu
                .draw(ctx.viewport, &ctx.vertices[..count])
                .map_err(gl_error)?;
        }
        Ok(())
    });
}

/// # Safety
/// `pixels` must be writable for `width * height * 4` bytes for a valid nonempty region.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn glReadPixels(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    format: u32,
    pixel_type: u32,
    pixels: *mut core::ffi::c_void,
) {
    with_context(true, |ctx| {
        if format != GL_RGBA || pixel_type != GL_UNSIGNED_BYTE {
            return Err(GL_INVALID_ENUM);
        }
        if width < 0 || height < 0 {
            return Err(GL_INVALID_VALUE);
        }
        if width == 0 || height == 0 {
            return Ok(());
        }
        let right = x.checked_add(width).ok_or(GL_INVALID_VALUE)?;
        let top = y.checked_add(height).ok_or(GL_INVALID_VALUE)?;
        if x < 0 || y < 0 || right > ctx.gpu.width as i32 || top > ctx.gpu.height as i32 {
            return Err(GL_INVALID_VALUE);
        }
        if pixels.is_null() {
            return Err(GL_INVALID_VALUE);
        }
        let size = width as usize * height as usize * 4;
        let out = unsafe { core::slice::from_raw_parts_mut(pixels.cast::<u8>(), size) };
        ctx.gpu
            .read(x as u32, y as u32, width as u32, height as u32, out)
            .map_err(gl_error)
    });
}
