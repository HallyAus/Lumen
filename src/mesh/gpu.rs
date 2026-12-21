//! CPU preparation happens on the file worker. OpenGL objects are created,
//! used and destroyed on the UI thread while eframe owns the current context.
use super::{Camera, Face};
use eframe::{egui_glow, glow};
use egui::{PaintCallback, Painter, Rect};
use glam::Vec3;
use std::{
    cell::RefCell,
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc,
    },
};

mod backend;

const COLD: u8 = 0;
const DRAWN: u8 = 1;
const SOFTWARE: u8 = 2;
const STRIDE: usize = 16;
const CREASE_DOT: f32 = 0.9063078; // cos(25 degrees)

pub(super) struct Geometry {
    // Position and a signed normal in GL_INT_2_10_10_10_REV format.
    vertices: Vec<u8>,
    state: AtomicU8,
}

#[derive(Clone, Copy)]
struct Corner {
    position: [u32; 3],
    index: u32,
}

fn packed(normal: Vec3) -> [u8; 4] {
    let component = |n: f32| ((n.clamp(-1., 1.) * 511.).round() as i32 as u32) & 1023;
    (component(normal.x) | (component(normal.y) << 10) | (component(normal.z) << 20)).to_ne_bytes()
}

fn corner_weight(face: &Face, i: usize) -> f32 {
    let a = face.p[(i + 1) % 3] - face.p[i];
    let b = face.p[(i + 2) % 3] - face.p[i];
    a.cross(b).length().atan2(a.dot(b))
}

impl Geometry {
    pub(super) fn new(faces: &[Face]) -> Self {
        let mut vertices = Vec::with_capacity(faces.len() * STRIDE * 3);
        let mut corners = Vec::with_capacity(faces.len() * 3);
        for (i, face) in faces.iter().enumerate() {
            for (j, point) in face.p.iter().enumerate() {
                for coordinate in point.to_array() {
                    vertices.extend_from_slice(&coordinate.to_ne_bytes());
                }
                vertices.extend_from_slice(&packed(face.normal));
                corners.push(Corner {
                    position: point
                        .to_array()
                        .map(|n| if n == 0. { 0 } else { n.to_bits() }),
                    index: (3 * i + j) as u32,
                });
            }
        }
        // Weld normals only at exactly coincident positions. Never merge
        // actual vertices or bridge across a narrow gap. Angle weighting
        // avoids introducing visible diagonal seams in a triangulated ring.
        corners.sort_unstable_by_key(|v| v.position);
        for group in corners.chunk_by(|a, b| a.position == b.position) {
            // Keep malformed or unusually high valence fans linear in cost.
            if !(2..=48).contains(&group.len()) {
                continue;
            }
            let mut weighted = [Vec3::ZERO; 48];
            for (v, sum) in group.iter().zip(&mut weighted) {
                let index = v.index as usize;
                let face = &faces[index / 3];
                *sum = face.normal * corner_weight(face, index % 3);
            }
            for v in group {
                let index = v.index as usize;
                let normal = faces[index / 3].normal;
                let mut average = Vec3::ZERO;
                for (w, &weight) in group.iter().zip(&weighted) {
                    if normal.dot(faces[w.index as usize / 3].normal) >= CREASE_DOT {
                        average += weight;
                    }
                }
                let start = STRIDE * index + 12;
                vertices[start..start + 4]
                    .copy_from_slice(&packed(average.try_normalize().unwrap_or(normal)));
            }
        }
        Self {
            vertices,
            state: AtomicU8::new(COLD),
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.state.load(Ordering::Relaxed) == DRAWN
    }
    pub(super) fn bytes(&self) -> usize {
        self.vertices.capacity()
    }
}

#[derive(Default)]
struct Session {
    renderer: Option<backend::Renderer>,
    info: String,
}

thread_local! {
    static SESSION: RefCell<Session> = RefCell::new(Session::default());
}

pub fn gpu_info() -> String {
    SESSION.with_borrow(|s| s.info.clone())
}

/// Called at the end of an app update. Invalidation drops the last strong
/// Geometry owner, allowing GPU cleanup even if another file is selected.
pub fn prune(gl: Option<&glow::Context>) {
    if let Some(gl) = gl {
        SESSION.with_borrow_mut(|s| {
            if let Some(renderer) = &mut s.renderer {
                renderer.prune(gl);
            }
        });
    }
}

pub fn shutdown(gl: Option<&glow::Context>) {
    SESSION.with_borrow_mut(|s| {
        if let (Some(gl), Some(renderer)) = (gl, s.renderer.take()) {
            renderer.destroy(gl);
        }
    });
}

pub(super) fn queue(painter: &Painter, rect: Rect, model: &Arc<Geometry>, camera: Camera) -> bool {
    if model.state.load(Ordering::Relaxed) == SOFTWARE {
        return false;
    }
    let model = model.clone();
    let ctx = painter.ctx().clone();
    let callback = egui_glow::CallbackFn::new(move |info, painter| {
        let viewport = info.viewport_in_pixels();
        if viewport.width_px <= 0 || viewport.height_px <= 0 {
            return;
        }
        let gl = painter.gl().as_ref();
        let result = SESSION.with_borrow_mut(|session| {
            let Session { renderer, info } = session;
            if renderer.is_none() {
                *renderer = Some(backend::Renderer::new(gl)?);
            }
            let renderer = renderer.as_mut().unwrap();
            let size = [viewport.width_px, viewport.height_px];
            renderer.paint(gl, &model, camera, size, info)
        });
        if let Err(error) = result {
            shutdown(Some(gl));
            SESSION.with_borrow_mut(|s| s.info = format!("Software fallback. {error}"));
            model.state.store(SOFTWARE, Ordering::Relaxed);
            ctx.request_repaint();
        } else if model.state.swap(DRAWN, Ordering::Relaxed) != DRAWN {
            ctx.request_repaint();
        }
    });
    painter.add(PaintCallback {
        rect,
        callback: Arc::new(callback),
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decoded(data: &Geometry, vertex: usize) -> Vec3 {
        let start = vertex * STRIDE + 12;
        let n = i32::from_ne_bytes(data.vertices[start..start + 4].try_into().unwrap());
        let at = |shift: u32| ((n << (22 - shift)) >> 22) as f32 / 511.;
        Vec3::new(at(0), at(10), at(20))
    }

    #[test]
    fn curved_surfaces_smooth_but_hard_edges_and_thin_walls_survive() {
        let arc = Vec3::new(0., 0.20, 0.98).normalize();
        let face = |normal: Vec3, origin| Face {
            p: [origin, Vec3::X, Vec3::Y],
            normal,
        };
        let data = Geometry::new(&[
            face(Vec3::Z, Vec3::ZERO),
            face(arc, Vec3::ZERO),
            face(-Vec3::X, Vec3::ZERO),
            face(arc, Vec3::Z * 1e-6),
        ]);
        assert_eq!(data.bytes(), 12 * STRIDE);
        let smooth = (arc + Vec3::Z).normalize();
        assert!(decoded(&data, 0).abs_diff_eq(smooth, 0.002));
        assert!(decoded(&data, 3).abs_diff_eq(smooth, 0.002));
        assert!(decoded(&data, 6).abs_diff_eq(-Vec3::X, 0.002));
        assert!(decoded(&data, 9).abs_diff_eq(arc, 0.002));
        assert_eq!(
            &data.vertices[9 * STRIDE + 8..9 * STRIDE + 12],
            &1e-6_f32.to_ne_bytes()
        );
    }
}
