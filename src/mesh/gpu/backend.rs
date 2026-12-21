//! Native desktop OpenGL 3.3. All driver calls are on eframe's current
//! context. The viewer owns its colour and depth attachments, never clears
//! the host framebuffer and restores all state it touches on every exit.
use super::{Camera, Geometry, STRIDE};
use eframe::glow::{self as gl, Context, HasContext};
use glam::{Mat3, Vec2};
use std::sync::{Arc, Weak};

const MAX_SAMPLES: i64 = 36 * 1024 * 1024;
type Result<T> = std::result::Result<T, String>;

fn target([w, h]: [i32; 2], max: i32) -> Result<[i32; 2]> {
    if w <= 0 || h <= 0 || w.max(h) > max || i64::from(w) * i64::from(h) > MAX_SAMPLES {
        return Err("Preview exceeds the framebuffer size supported by the driver.".into());
    }
    // Prefer four subpixels per physical display pixel. Ultra-wide surfaces
    // still render at native resolution, with a directional antialiasing pass.
    let scale = if w.max(h) <= max / 2 && i64::from(w) * i64::from(h) <= MAX_SAMPLES / 4 {
        2
    } else {
        1
    };
    Ok([w * scale, h * scale])
}

fn projection([w, h]: [i32; 2], camera: Camera) -> [f32; 4] {
    let radius = 0.96 * w.min(h) as f32 * camera.zoom;
    let factors = Vec2::splat(radius) / Vec2::new(w as f32, h as f32);
    [factors.x, factors.y, camera.pan.x * 2., -camera.pan.y * 2.]
}

struct Saved<'a> {
    gl: &'a Context,
    fbo: Option<gl::Framebuffer>,
    program: Option<gl::Program>,
    vao: Option<gl::VertexArray>,
    buffer: Option<gl::Buffer>,
    unpack: Option<gl::Buffer>,
    active: u32,
    units: [(Option<gl::Texture>, Option<gl::Sampler>); 2],
    viewport: [i32; 4],
    depth_func: u32,
    depth_mask: bool,
    flags: [(u32, bool); 4],
}

impl<'a> Saved<'a> {
    unsafe fn capture(gl: &'a Context) -> Self {
        let mut viewport = [0; 4];
        gl.get_parameter_i32_slice(gl::VIEWPORT, &mut viewport);
        let active = gl.get_parameter_i32(gl::ACTIVE_TEXTURE) as u32;
        let units = [0, 1].map(|i| {
            gl.active_texture(gl::TEXTURE0 + i);
            let state = (
                gl.get_parameter_texture(gl::TEXTURE_BINDING_2D),
                gl.get_parameter_sampler(gl::SAMPLER_BINDING),
            );
            gl.bind_sampler(i, None);
            state
        });
        Self {
            gl,
            active,
            units,
            viewport,
            fbo: gl.get_parameter_framebuffer(gl::DRAW_FRAMEBUFFER_BINDING),
            program: gl.get_parameter_program(gl::CURRENT_PROGRAM),
            vao: gl.get_parameter_vertex_array(gl::VERTEX_ARRAY_BINDING),
            buffer: gl.get_parameter_buffer(gl::ARRAY_BUFFER_BINDING),
            unpack: gl.get_parameter_buffer(gl::PIXEL_UNPACK_BUFFER_BINDING),
            depth_func: gl.get_parameter_i32(gl::DEPTH_FUNC) as u32,
            depth_mask: gl.get_parameter_bool(gl::DEPTH_WRITEMASK),
            flags: [gl::BLEND, gl::DEPTH_TEST, gl::CULL_FACE, gl::SCISSOR_TEST]
                .map(|k| (k, gl.is_enabled(k))),
        }
    }

    unsafe fn restore_target(&self) {
        let [x, y, w, h] = self.viewport;
        self.gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, self.fbo);
        self.gl.viewport(x, y, w, h);
    }
}

impl Drop for Saved<'_> {
    fn drop(&mut self) {
        // SAFETY: Saved is local to the paint callback and dropped before
        // returning to egui. All saved handles belong to that same context.
        unsafe {
            let gl = self.gl;
            self.restore_target();
            gl.use_program(self.program);
            gl.bind_vertex_array(self.vao);
            gl.bind_buffer(gl::ARRAY_BUFFER, self.buffer);
            gl.bind_buffer(gl::PIXEL_UNPACK_BUFFER, self.unpack);
            for (i, (texture, sampler)) in self.units.into_iter().enumerate() {
                gl.active_texture(gl::TEXTURE0 + i as u32);
                gl.bind_texture(gl::TEXTURE_2D, texture);
                gl.bind_sampler(i as u32, sampler);
            }
            gl.active_texture(self.active);
            gl.depth_func(self.depth_func);
            gl.depth_mask(self.depth_mask);
            for (flag, enabled) in self.flags {
                if enabled {
                    gl.enable(flag);
                } else {
                    gl.disable(flag);
                }
            }
        }
    }
}

unsafe fn program(gl: &Context, vertex: &str, fragment: &str) -> Result<gl::Program> {
    let program = gl.create_program()?;
    let result = (|| -> Result<()> {
        for (kind, source) in [(gl::VERTEX_SHADER, vertex), (gl::FRAGMENT_SHADER, fragment)] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, source);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                let reason = gl.get_shader_info_log(shader);
                gl.delete_shader(shader);
                return Err(format!("Shader compilation failed. {reason}"));
            }
            gl.attach_shader(program, shader);
            // The attachment keeps it alive until the program is deleted.
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(format!(
                "Shader link failed. {}",
                gl.get_program_info_log(program)
            ));
        }
        Ok(())
    })();
    if let Err(e) = result {
        gl.delete_program(program);
        return Err(e);
    }
    Ok(program)
}

#[derive(Default)]
pub(super) struct Renderer {
    material: Option<gl::Program>,
    composite: Option<gl::Program>,
    buffer: Option<gl::Buffer>,
    vao: Option<gl::VertexArray>,
    fbo: Option<gl::Framebuffer>,
    colour: Option<gl::Texture>,
    depth: Option<gl::Texture>,
    geometry: Weak<Geometry>,
    size: [i32; 2],
    last: Option<(Camera, [i32; 2])>,
    max: i32,
    description: String,
}

impl Renderer {
    pub(super) fn new(gl: &Context) -> Result<Self> {
        let version = gl.version();
        if version.is_embedded || (version.major, version.minor) < (3, 3) {
            return Err("Desktop OpenGL 3.3 is unavailable.".into());
        }
        let mut renderer = Self::default();
        // SAFETY: called only from the active glow callback.
        unsafe {
            renderer.max = gl.get_parameter_i32(gl::MAX_TEXTURE_SIZE);
            renderer.description = format!(
                "{} • {} • OpenGL {}",
                gl.get_parameter_string(gl::VENDOR),
                gl.get_parameter_string(gl::RENDERER),
                gl.get_parameter_string(gl::VERSION)
            );
            renderer.material = Some(program(
                gl,
                include_str!("surface.vert"),
                include_str!("surface.frag"),
            )?);
            match program(
                gl,
                include_str!("resolve.vert"),
                include_str!("resolve.frag"),
            ) {
                Ok(p) => renderer.composite = Some(p),
                Err(e) => {
                    renderer.destroy(gl);
                    return Err(e);
                }
            }
        }
        Ok(renderer)
    }

    pub(super) fn prune(&mut self, gl: &Context) {
        if self.buffer.is_some() && self.geometry.strong_count() == 0 {
            // SAFETY: called on the GL thread and never during a draw.
            unsafe {
                self.release_model(gl);
                self.release_target(gl);
            }
        }
    }

    pub(super) fn destroy(mut self, gl: &Context) {
        // SAFETY: the parent passes the matching current context on exit.
        unsafe {
            self.release_model(gl);
            self.release_target(gl);
            if let Some(p) = self.material.take() {
                gl.delete_program(p);
            }
            if let Some(p) = self.composite.take() {
                gl.delete_program(p);
            }
        }
    }

    unsafe fn release_model(&mut self, gl: &Context) {
        if let Some(vao) = self.vao.take() {
            gl.delete_vertex_array(vao);
        }
        if let Some(buffer) = self.buffer.take() {
            gl.delete_buffer(buffer);
        }
        self.geometry = Weak::new();
        self.last = None;
    }

    unsafe fn release_target(&mut self, gl: &Context) {
        if let Some(fbo) = self.fbo.take() {
            gl.delete_framebuffer(fbo);
        }
        if let Some(texture) = self.colour.take() {
            gl.delete_texture(texture);
        }
        if let Some(texture) = self.depth.take() {
            gl.delete_texture(texture);
        }
        self.size = [0, 0];
        self.last = None;
    }

    unsafe fn upload(&mut self, gl: &Context, geometry: &Arc<Geometry>) -> Result<()> {
        self.release_model(gl);
        self.geometry = Arc::downgrade(geometry);
        self.vao = Some(gl.create_vertex_array()?);
        self.buffer = Some(gl.create_buffer()?);
        gl.bind_vertex_array(self.vao);
        gl.bind_buffer(gl::ARRAY_BUFFER, self.buffer);
        gl.buffer_data_u8_slice(gl::ARRAY_BUFFER, &geometry.vertices, gl::STATIC_DRAW);
        if gl.get_buffer_parameter_i32(gl::ARRAY_BUFFER, gl::BUFFER_SIZE)
            != geometry.vertices.len() as i32
        {
            return Err("OpenGL could not allocate the model vertex buffer.".into());
        }
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 3, gl::FLOAT, false, STRIDE as i32, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_f32(1, 4, gl::INT_2_10_10_10_REV, true, STRIDE as i32, 12);
        Ok(())
    }

    unsafe fn allocate(&mut self, gl: &Context, size: [i32; 2]) -> Result<()> {
        self.release_target(gl);
        self.fbo = Some(gl.create_framebuffer()?);
        self.colour = Some(gl.create_texture()?);
        self.depth = Some(gl.create_texture()?);
        gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, self.fbo);
        gl.bind_buffer(gl::PIXEL_UNPACK_BUFFER, None);
        gl.active_texture(gl::TEXTURE0);
        for (texture, attachment, storage, format, kind, filter) in [
            (
                self.colour,
                gl::COLOR_ATTACHMENT0,
                gl::RGBA8,
                gl::RGBA,
                gl::UNSIGNED_BYTE,
                gl::LINEAR,
            ),
            (
                self.depth,
                gl::DEPTH_ATTACHMENT,
                gl::DEPTH_COMPONENT24,
                gl::DEPTH_COMPONENT,
                gl::UNSIGNED_INT,
                gl::NEAREST,
            ),
        ] {
            gl.bind_texture(gl::TEXTURE_2D, texture);
            for (param, value) in [
                (gl::TEXTURE_MIN_FILTER, filter),
                (gl::TEXTURE_MAG_FILTER, filter),
                (gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE),
                (gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(gl::TEXTURE_2D, param, value as i32);
            }
            gl.tex_image_2d(
                gl::TEXTURE_2D,
                0,
                storage as i32,
                size[0],
                size[1],
                0,
                format,
                kind,
                gl::PixelUnpackData::Slice(None),
            );
            gl.framebuffer_texture_2d(gl::DRAW_FRAMEBUFFER, attachment, gl::TEXTURE_2D, texture, 0);
        }
        if gl.check_framebuffer_status(gl::DRAW_FRAMEBUFFER) != gl::FRAMEBUFFER_COMPLETE {
            return Err(
                "The graphics driver could not allocate the colour and depth surfaces.".into(),
            );
        }
        self.size = size;
        Ok(())
    }

    pub(super) fn paint(
        &mut self,
        gl: &Context,
        geometry: &Arc<Geometry>,
        camera: Camera,
        size: [i32; 2],
        info: &mut String,
    ) -> Result<()> {
        let samples = target(size, self.max)?;
        let changed = !self.geometry.ptr_eq(&Arc::downgrade(geometry));
        let count = (geometry.vertices.len() / STRIDE) as i32;
        // SAFETY: the callback owns the current context for this entire
        // scope. The input is a bounded interleaved vertex stream prepared
        // by Geometry. The guard restores host bindings on errors too.
        unsafe {
            let state = Saved::capture(gl);
            if changed {
                self.upload(gl, geometry)?;
            }
            if samples != self.size {
                self.allocate(gl, samples)?;
            }
            gl.bind_vertex_array(self.vao);
            gl.disable(gl::CULL_FACE);
            if self.last != Some((camera, size)) {
                gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, self.fbo);
                gl.viewport(0, 0, samples[0], samples[1]);
                gl.disable(gl::SCISSOR_TEST);
                gl.disable(gl::BLEND);
                gl.enable(gl::DEPTH_TEST);
                gl.depth_func(gl::LESS);
                gl.depth_mask(true);
                gl.clear_buffer_f32_slice(gl::COLOR, 0, &[0.; 4]);
                gl.clear_buffer_f32_slice(gl::DEPTH, 0, &[1.; 4]);
                gl.use_program(self.material);
                let program = self.material.unwrap();
                let rotation = Mat3::from_quat(camera.rotation()).to_cols_array();
                gl.uniform_matrix_3_f32_slice(
                    gl.get_uniform_location(program, "rotation").as_ref(),
                    false,
                    &rotation,
                );
                gl.uniform_4_f32_slice(
                    gl.get_uniform_location(program, "projection").as_ref(),
                    &projection(size, camera),
                );
                gl.draw_arrays(gl::TRIANGLES, 0, count);
                self.last = Some((camera, size));
                *info = format!("{}\n{} × {} physical pixels • {} × {} samples • {} • 24 bit depth • {} triangles",
                    self.description,size[0],size[1],samples[0],samples[1],
                    if size == samples {"edge filtering"} else {"4× SSAA"},count/3);
            }
            // egui has set a clip box and a premultiplied blend function for
            // this region. Resolve over the existing painted background.
            state.restore_target();
            gl.enable(gl::SCISSOR_TEST);
            gl.enable(gl::BLEND);
            gl.disable(gl::DEPTH_TEST);
            gl.depth_mask(false);
            gl.use_program(self.composite);
            let program = self.composite.unwrap();
            for (i, texture, name) in [(0, self.colour, "scene"), (1, self.depth, "depthMap")] {
                gl.active_texture(gl::TEXTURE0 + i);
                gl.bind_texture(gl::TEXTURE_2D, texture);
                gl.uniform_1_i32(gl.get_uniform_location(program, name).as_ref(), i as i32);
            }
            gl.uniform_2_f32(
                gl.get_uniform_location(program, "viewportSize").as_ref(),
                size[0] as f32,
                size[1] as f32,
            );
            gl.uniform_1_f32(
                gl.get_uniform_location(program, "zoom").as_ref(),
                camera.zoom,
            );
            gl.draw_arrays(gl::TRIANGLES, 0, 3);
            let error = gl.get_error();
            if error != gl::NO_ERROR {
                return Err(format!("OpenGL reported error {error:#x}."));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn target_preserves_physical_pixels_and_supersamples_4k() {
        assert_eq!(target([2017, 1101], 16384).unwrap(), [4034, 2202]);
        assert_eq!(target([3840, 2160], 16384).unwrap(), [7680, 4320]);
        assert_eq!(target([5120, 2880], 16384).unwrap(), [5120, 2880]);
        assert!(target([16385, 100], 16384).is_err());
        assert!(target([100, 0], 16384).is_err());
    }

    #[test]
    fn camera_fits_every_axis_without_stretching_or_depth_clipping() {
        for size in [[400, 950], [1200, 430], [1350, 1350]] {
            for (yaw, tilt) in [(0., 0.), (0., -1.5707964), (-0.6, -0.95), (-3., 2.)] {
                let camera = Camera {
                    yaw,
                    tilt,
                    ..Camera::default()
                };
                let [x, y, dx, dy] = projection(size, camera);
                assert!((x * size[0] as f32 - y * size[1] as f32).abs() < 0.001);
                for v in [Vec3::X, Vec3::Y, Vec3::Z, Vec3::ONE.normalize()] {
                    let p = camera.rotation() * v;
                    assert!(
                        (p.x * x + dx).abs() < 1.
                            && (p.y * y + dy).abs() < 1.
                            && (0.96 * p.z).abs() < 1.
                    );
                }
            }
        }
    }
}
