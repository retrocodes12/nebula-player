//! A small batched 2D renderer on OpenGL ES 2.0: one shader draws solid and
//! rounded rectangles, rings, lines, pictures and text. Quads are collected and
//! sent in as few draw calls as the textures in use allow.
use crate::gl;
use std::ffi::{c_void, CString};

pub type Color = [u8; 4];

pub const WHITE: Color = [255, 255, 255, 255];
pub const BLACK: Color = [0, 0, 0, 255];

pub fn alpha(c: Color, a: f32) -> Color {
    [c[0], c[1], c[2], (c[3] as f32 * a.clamp(0.0, 1.0)) as u8]
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    /// The point inside its rectangle (from the centre), then the half size.
    rect: [f32; 4],
    /// Corner radius, stroke width (0 = filled).
    rs: [f32; 2],
    col: Color,
    /// How much the texture's colour and its alpha count: picture, glyph.
    mix: [u8; 4],
}

const VS: &str = "
attribute vec2 a_pos; attribute vec2 a_uv; attribute vec4 a_rect; attribute vec2 a_rs;
attribute vec4 a_col; attribute vec4 a_mix;
uniform vec2 u_res;
varying vec2 v_uv; varying vec4 v_rect; varying vec2 v_rs; varying vec4 v_col; varying vec2 v_mix;
void main() {
  v_uv = a_uv; v_rect = a_rect; v_rs = a_rs; v_col = a_col; v_mix = a_mix.xy;
  gl_Position = vec4(a_pos.x / u_res.x * 2.0 - 1.0, 1.0 - a_pos.y / u_res.y * 2.0, 0.0, 1.0);
}";

const FS: &str = "
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
uniform sampler2D u_tex;
varying vec2 v_uv; varying vec4 v_rect; varying vec2 v_rs; varying vec4 v_col; varying vec2 v_mix;
void main() {
  vec4 t = texture2D(u_tex, v_uv);
  vec4 c = v_col;
  c.rgb *= mix(vec3(1.0), t.rgb, v_mix.x);
  c.a *= mix(1.0, t.a, v_mix.y);
  vec2 q = abs(v_rect.xy) - v_rect.zw + v_rs.x;
  float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - v_rs.x;
  float a = clamp(0.5 - d, 0.0, 1.0);
  a *= mix(1.0, clamp(d + v_rs.y + 0.5, 0.0, 1.0), step(0.001, v_rs.y));
  c.a *= a;
  gl_FragColor = vec4(c.rgb * c.a, c.a);
}";

const MAX_QUADS: usize = 8192;
/// A half size no pixel reaches the edge of: turns the edge maths off.
const NO_EDGE: f32 = 3.0e4;

pub struct Renderer {
    verts: Vec<Vertex>,
    vbo: u32,
    u_res: i32,
    tex: u32,
    white: u32,
    pub w: f32,
    pub h: f32,
    pub calls: u32,
    pub quads: u32,
    /// Screen pixels painted this frame, the clear included (development: overdraw is what a TV's GPU feels first).
    pub painted: f64,
    measure: bool,
}

unsafe fn compile(kind: gl::Enum, src: &str) -> Result<u32, String> {
    let s = gl::glCreateShader(kind);
    let c = CString::new(src).unwrap();
    gl::glShaderSource(s, 1, &c.as_ptr(), std::ptr::null());
    gl::glCompileShader(s);
    let mut ok = 0;
    gl::glGetShaderiv(s, gl::COMPILE_STATUS, &mut ok);
    if ok == 0 {
        let mut log = vec![0u8; 1024];
        let mut n = 0;
        gl::glGetShaderInfoLog(s, 1024, &mut n, log.as_mut_ptr() as *mut _);
        return Err(String::from_utf8_lossy(&log[..n.max(0) as usize]).into_owned());
    }
    Ok(s)
}

impl Renderer {
    pub fn new(w: i32, h: i32) -> Result<Renderer, String> {
        unsafe {
            let prog = gl::glCreateProgram();
            gl::glAttachShader(prog, compile(gl::VERTEX_SHADER, VS)?);
            gl::glAttachShader(prog, compile(gl::FRAGMENT_SHADER, FS)?);
            for (i, name) in ["a_pos", "a_uv", "a_rect", "a_rs", "a_col", "a_mix"].iter().enumerate() {
                let c = CString::new(*name).unwrap();
                gl::glBindAttribLocation(prog, i as u32, c.as_ptr());
            }
            gl::glLinkProgram(prog);
            let mut ok = 0;
            gl::glGetProgramiv(prog, gl::LINK_STATUS, &mut ok);
            if ok == 0 {
                return Err("shader program did not link".into());
            }
            gl::glUseProgram(prog);
            let u_res = gl::glGetUniformLocation(prog, c"u_res".as_ptr());
            gl::glUniform1i(gl::glGetUniformLocation(prog, c"u_tex".as_ptr()), 0);

            let (mut vbo, mut ibo) = (0, 0);
            gl::glGenBuffers(1, &mut vbo);
            gl::glGenBuffers(1, &mut ibo);
            let mut idx: Vec<u16> = Vec::with_capacity(MAX_QUADS * 6);
            for q in 0..MAX_QUADS as u16 {
                let b = q * 4;
                idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
            }
            gl::glBindBuffer(gl::ELEMENT_ARRAY_BUFFER, ibo);
            gl::glBufferData(gl::ELEMENT_ARRAY_BUFFER, (idx.len() * 2) as isize, idx.as_ptr() as *const c_void, gl::STATIC_DRAW);
            gl::glBindBuffer(gl::ARRAY_BUFFER, vbo);
            let stride = std::mem::size_of::<Vertex>() as i32;
            let attrs: [(i32, gl::Enum, u8, usize); 6] =
                [(2, gl::FLOAT, 0, 0), (2, gl::FLOAT, 0, 8), (4, gl::FLOAT, 0, 16), (2, gl::FLOAT, 0, 32), (4, gl::UNSIGNED_BYTE, 1, 40), (4, gl::UNSIGNED_BYTE, 1, 44)];
            for (i, (n, kind, norm, off)) in attrs.iter().enumerate() {
                gl::glEnableVertexAttribArray(i as u32);
                gl::glVertexAttribPointer(i as u32, *n, *kind, *norm, stride, *off as *const c_void);
            }
            gl::glDisable(gl::DEPTH_TEST);
            gl::glDisable(gl::CULL_FACE);
            gl::glEnable(gl::BLEND);
            gl::glBlendFunc(gl::ONE, gl::ONE_MINUS_SRC_ALPHA);
            gl::glPixelStorei(gl::UNPACK_ALIGNMENT, 1);
            gl::glActiveTexture(gl::TEXTURE0);
            let mut r = Renderer { verts: Vec::with_capacity(4096), vbo, u_res, tex: 0, white: 0, w: w as f32, h: h as f32, calls: 0, quads: 0, painted: 0.0, measure: std::env::var_os("NEBULA_PHASES").is_some() };
            r.white = r.texture(1, 1, gl::RGB, Some(&[255, 255, 255]));
            r.tex = r.white;
            Ok(r)
        }
    }

    /// A new texture; `data` None leaves it to be filled by `upload_rows`.
    pub fn texture(&mut self, w: i32, h: i32, format: gl::Enum, data: Option<&[u8]>) -> u32 {
        self.flush();
        let mut t = 0;
        unsafe {
            gl::glGenTextures(1, &mut t);
            gl::glBindTexture(gl::TEXTURE_2D, t);
            gl::glTexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR);
            gl::glTexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR);
            gl::glTexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE);
            gl::glTexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE);
            let p = data.map_or(std::ptr::null(), |d| d.as_ptr() as *const c_void);
            gl::glTexImage2D(gl::TEXTURE_2D, 0, format as i32, w, h, 0, format, gl::UNSIGNED_BYTE, p);
            gl::glBindTexture(gl::TEXTURE_2D, self.tex);
        }
        t
    }

    pub fn upload_rows(&mut self, tex: u32, w: i32, y: i32, rows: i32, format: gl::Enum, data: &[u8]) {
        self.flush();
        unsafe {
            gl::glBindTexture(gl::TEXTURE_2D, tex);
            gl::glTexSubImage2D(gl::TEXTURE_2D, 0, 0, y, w, rows, format, gl::UNSIGNED_BYTE, data.as_ptr() as *const c_void);
            gl::glBindTexture(gl::TEXTURE_2D, self.tex);
        }
    }

    pub fn delete_texture(&mut self, tex: u32) {
        self.flush();
        unsafe { gl::glDeleteTextures(1, &tex) }
    }

    /// Starts a frame on a given background. Alpha 0 leaves the window see-through,
    /// which is how a video playing on the layer underneath shows.
    pub fn begin_clear(&mut self, rgba: [f32; 4]) {
        self.calls = 0;
        self.quads = 0;
        self.painted = (self.w * self.h) as f64;
        unsafe {
            gl::glViewport(0, 0, self.w as i32, self.h as i32);
            gl::glUniform2f(self.u_res, self.w, self.h);
            gl::glClearColor(rgba[0], rgba[1], rgba[2], rgba[3]);
            gl::glClear(gl::COLOR_BUFFER_BIT);
        }
    }

    pub fn flush(&mut self) {
        if self.verts.is_empty() {
            return;
        }
        let n = self.verts.len() / 4;
        unsafe {
            gl::glBindTexture(gl::TEXTURE_2D, self.tex);
            gl::glBindBuffer(gl::ARRAY_BUFFER, self.vbo);
            gl::glBufferData(gl::ARRAY_BUFFER, (self.verts.len() * std::mem::size_of::<Vertex>()) as isize, self.verts.as_ptr() as *const c_void, gl::STREAM_DRAW);
            gl::glDrawElements(gl::TRIANGLES, (n * 6) as i32, gl::UNSIGNED_SHORT, std::ptr::null());
        }
        self.calls += 1;
        self.quads += n as u32;
        self.verts.clear();
    }

    #[allow(clippy::too_many_arguments)]
    fn push(&mut self, tex: Option<u32>, mix: [u8; 2], p: [[f32; 2]; 4], uv: [f32; 4], half: [f32; 2], edge: [f32; 2], rs: [f32; 2], col: [Color; 4]) {
        // A solid shape ignores the texture, so it rides along with whatever is bound.
        if let Some(t) = tex {
            if t != self.tex {
                self.flush();
                self.tex = t;
            }
        }
        if self.verts.len() >= MAX_QUADS * 4 {
            self.flush();
        }
        if self.measure {
            let (x0, x1) = (p.iter().map(|q| q[0]).fold(f32::MAX, f32::min).max(0.0), p.iter().map(|q| q[0]).fold(f32::MIN, f32::max).min(self.w));
            let (y0, y1) = (p.iter().map(|q| q[1]).fold(f32::MAX, f32::min).max(0.0), p.iter().map(|q| q[1]).fold(f32::MIN, f32::max).min(self.h));
            self.painted += ((x1 - x0).max(0.0) * (y1 - y0).max(0.0)) as f64;
        }
        let uvs = [[uv[0], uv[1]], [uv[2], uv[1]], [uv[2], uv[3]], [uv[0], uv[3]]];
        let loc = [[-half[0], -half[1]], [half[0], -half[1]], [half[0], half[1]], [-half[0], half[1]]];
        for i in 0..4 {
            self.verts.push(Vertex { pos: p[i], uv: uvs[i], rect: [loc[i][0], loc[i][1], edge[0], edge[1]], rs, col: col[i], mix: [mix[0], mix[1], 0, 0] });
        }
    }

    fn corners(x: f32, y: f32, w: f32, h: f32) -> [[f32; 2]; 4] {
        [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
    }

    /// A plain rectangle with exact edges.
    pub fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, c: Color) {
        self.push(None, [0, 0], Self::corners(x, y, w, h), [0.0; 4], [w / 2.0, h / 2.0], [NO_EDGE, NO_EDGE], [0.0, 0.0], [c; 4]);
    }

    /// A rectangle whose corners carry their own colours: top left, top right, bottom right, bottom left.
    pub fn gradient(&mut self, x: f32, y: f32, w: f32, h: f32, c: [Color; 4]) {
        self.push(None, [0, 0], Self::corners(x, y, w, h), [0.0; 4], [w / 2.0, h / 2.0], [NO_EDGE, NO_EDGE], [0.0, 0.0], c);
    }

    pub fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
        self.push(None, [0, 0], Self::corners(x, y, w, h), [0.0; 4], [w / 2.0, h / 2.0], [w / 2.0, h / 2.0], [r, 0.0], [c; 4]);
    }

    /// An outline of `stroke` pixels, drawn inside the rectangle.
    pub fn ring(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, stroke: f32, c: Color) {
        self.push(None, [0, 0], Self::corners(x, y, w, h), [0.0; 4], [w / 2.0, h / 2.0], [w / 2.0, h / 2.0], [r, stroke], [c; 4]);
    }

    /// A picture with rounded corners. `uv` = left, top, right, bottom of the part to show.
    pub fn image(&mut self, tex: u32, x: f32, y: f32, w: f32, h: f32, r: f32, uv: [f32; 4], tint: Color) {
        let edge = if r > 0.0 { [w / 2.0, h / 2.0] } else { [NO_EDGE, NO_EDGE] };
        // A picture's own transparency counts (a picture without any is opaque everywhere).
        self.push(Some(tex), [255, 255], Self::corners(x, y, w, h), uv, [w / 2.0, h / 2.0], edge, [r, 0.0], [tint; 4]);
    }

    pub fn glyph(&mut self, tex: u32, x: f32, y: f32, w: f32, h: f32, uv: [f32; 4], c: Color) {
        self.push(Some(tex), [0, 255], Self::corners(x, y, w, h), uv, [w / 2.0, h / 2.0], [NO_EDGE, NO_EDGE], [0.0, 0.0], [c; 4]);
    }

    /// Limits drawing to a rectangle (screen pixels, from the top left), or lifts the limit.
    pub fn clip(&mut self, rect: Option<[f32; 4]>) {
        self.flush();
        unsafe {
            match rect {
                Some([x, y, w, h]) => {
                    gl::glEnable(gl::SCISSOR_TEST);
                    gl::glScissor(x as i32, (self.h - y - h) as i32, w.max(0.0) as i32, h.max(0.0) as i32);
                }
                None => gl::glDisable(gl::SCISSOR_TEST),
            }
        }
    }

    /// Part of a circle's outline, from angle `from` to `to` (radians, clockwise from the right).
    pub fn arc(&mut self, cx: f32, cy: f32, radius: f32, from: f32, to: f32, th: f32, c: Color) {
        let steps = (((to - from).abs() * radius / 6.0).ceil() as usize).clamp(4, 48);
        let at = |i: usize| {
            let a = from + (to - from) * i as f32 / steps as f32;
            (cx + radius * a.cos(), cy + radius * a.sin())
        };
        for i in 0..steps {
            let ((x1, y1), (x2, y2)) = (at(i), at(i + 1));
            self.line(x1, y1, x2, y2, th, c);
        }
    }

    /// A line with round ends.
    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, th: f32, c: Color) {
        let (dx, dy) = (x2 - x1, y2 - y1);
        let len = (dx * dx + dy * dy).sqrt().max(0.001);
        let (ux, uy) = (dx / len, dy / len);
        let (hl, ht) = (len / 2.0 + th / 2.0, th / 2.0);
        let (cx, cy) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
        let at = |a: f32, b: f32| [cx + ux * a - uy * b, cy + uy * a + ux * b];
        let p = [at(-hl, -ht), at(hl, -ht), at(hl, ht), at(-hl, ht)];
        self.push(None, [0, 0], p, [0.0; 4], [hl, ht], [hl, ht], [ht, 0.0], [c; 4]);
    }

    /// The finished frame as RGB rows from the top, for a screenshot.
    pub fn read_pixels(&mut self) -> (u32, u32, Vec<u8>) {
        self.flush();
        let (w, h) = (self.w as usize, self.h as usize);
        let mut buf = vec![0u8; w * h * 4];
        unsafe {
            gl::glPixelStorei(gl::PACK_ALIGNMENT, 1);
            gl::glReadPixels(0, 0, w as i32, h as i32, gl::RGBA, gl::UNSIGNED_BYTE, buf.as_mut_ptr() as *mut c_void);
        }
        let mut out = Vec::with_capacity(w * h * 3);
        for row in (0..h).rev() {
            for px in buf[row * w * 4..(row + 1) * w * 4].chunks_exact(4) {
                out.extend_from_slice(&px[..3]);
            }
        }
        (w as u32, h as u32, out)
    }
}
