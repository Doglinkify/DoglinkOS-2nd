use dlos_app_rt::{opengl::*, println, sys_info};

const WIDTH: usize = 36;
const HEIGHT: usize = 32;

fn render() -> Result<(), &'static str> {
    if dlos_gl_create_context(0, HEIGHT as i32) != -2 {
        return Err("invalid context dimensions accepted");
    }
    let rc = dlos_gl_create_context(WIDTH as i32, HEIGHT as i32);
    if rc != 0 {
        return Err(if rc == -1 {
            "/dev/virgl unavailable"
        } else {
            "context creation"
        });
    }
    let result = draw_and_check();
    dlos_gl_destroy_context();
    result
}

fn draw_and_check() -> Result<(), &'static str> {
    glBegin(u32::MAX);
    if glGetError() != GL_INVALID_ENUM || glGetError() != GL_NO_ERROR {
        return Err("glGetError did not report and clear GL_INVALID_ENUM");
    }
    glViewport(8, 2, 16, 18);
    glClearColor(0.0, 0.0, 1.0, 1.0);
    glClear(GL_COLOR_BUFFER_BIT);
    glBegin(GL_TRIANGLES);
    glClear(GL_COLOR_BUFFER_BIT);
    glColor3f(1.0, 0.0, 0.0);
    glVertex2f(-0.8, -0.7);
    glColor3f(0.0, 1.0, 0.0);
    glVertex2f(0.8, -0.7);
    glVertex2f(0.0, 0.8);
    glEnd();
    if glGetError() != GL_INVALID_OPERATION || glGetError() != GL_NO_ERROR {
        return Err("glClear inside glBegin/glEnd was not rejected");
    }

    let mut pixels = [0_u8; WIDTH * HEIGHT * 4];
    unsafe {
        glReadPixels(
            0,
            0,
            WIDTH as i32,
            HEIGHT as i32,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            pixels.as_mut_ptr().cast(),
        );
    }
    if glGetError() != GL_NO_ERROR {
        return Err("readback");
    }
    let pixel = |x, y| &pixels[(y * WIDTH + x) * 4..][..4];
    let left = pixel(13, 7);
    let right = pixel(19, 7);
    let blue = [0, 0, 255, 255];
    if pixel(0, 0) != blue
        || pixel(13, HEIGHT - 1 - 7) != blue
        || left[0] <= right[0]
        || left[1] >= right[1]
        || left[2..] != [0, 255]
        || right[2..] != [0, 255]
    {
        println!(
            "opengl-demo: left={left:?}, right={right:?}, reflected={:?}",
            pixel(13, HEIGHT - 1 - 7)
        );
        return Err("RGBA, viewport or interpolated colors");
    }
    let mut single = [0; 4];
    unsafe {
        glReadPixels(
            13,
            7,
            1,
            1,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            single.as_mut_ptr().cast(),
        )
    };
    if glGetError() != GL_NO_ERROR || single != left {
        return Err("subrectangle readback differs from full readback");
    }

    let (w, h, base, pitch) = (
        sys_info(6).unwrap_or(0),
        sys_info(7).unwrap_or(0),
        sys_info(8).unwrap_or(0),
        sys_info(9).unwrap_or(0),
    );
    const SCALE: usize = 5;
    if base != 0 && w >= WIDTH * SCALE && h >= HEIGHT * SCALE {
        for y in 0..HEIGHT * SCALE {
            for x in 0..WIDTH * SCALE {
                let p = pixel(x / SCALE, HEIGHT - 1 - y / SCALE);
                let rgb = u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2]);
                unsafe { ((base + y * pitch + x * 4) as *mut u32).write_volatile(rgb) };
            }
        }
    }
    Ok(())
}

pub fn run() {
    match render() {
        Ok(()) => println!("opengl-demo: fixed-function GPU readback passed"),
        Err("/dev/virgl unavailable") => println!("opengl-demo: /dev/virgl unavailable"),
        Err(error) => println!("opengl-demo: FAILED: {error}"),
    }
}
