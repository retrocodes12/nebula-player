//! The OpenGL ES 2.0 calls the renderer uses, declared by hand.
#![allow(non_snake_case, dead_code)]
use std::ffi::{c_char, c_void};

pub type Enum = u32;
pub const TRIANGLES: Enum = 0x0004;
pub const BLEND: Enum = 0x0BE2;
pub const DEPTH_TEST: Enum = 0x0B71;
pub const CULL_FACE: Enum = 0x0B44;
pub const SCISSOR_TEST: Enum = 0x0C11;
pub const ONE: Enum = 1;
pub const ONE_MINUS_SRC_ALPHA: Enum = 0x0303;
pub const COLOR_BUFFER_BIT: u32 = 0x4000;
pub const TEXTURE_2D: Enum = 0x0DE1;
pub const TEXTURE_MIN_FILTER: Enum = 0x2801;
pub const TEXTURE_MAG_FILTER: Enum = 0x2800;
pub const TEXTURE_WRAP_S: Enum = 0x2802;
pub const TEXTURE_WRAP_T: Enum = 0x2803;
pub const LINEAR: i32 = 0x2601;
pub const CLAMP_TO_EDGE: i32 = 0x812F;
pub const ALPHA: Enum = 0x1906;
pub const RGB: Enum = 0x1907;
pub const RGBA: Enum = 0x1908;
pub const UNSIGNED_BYTE: Enum = 0x1401;
pub const UNSIGNED_SHORT: Enum = 0x1403;
pub const FLOAT: Enum = 0x1406;
pub const UNPACK_ALIGNMENT: Enum = 0x0CF5;
pub const PACK_ALIGNMENT: Enum = 0x0D05;
pub const ARRAY_BUFFER: Enum = 0x8892;
pub const ELEMENT_ARRAY_BUFFER: Enum = 0x8893;
pub const STATIC_DRAW: Enum = 0x88E4;
pub const STREAM_DRAW: Enum = 0x88E0;
pub const FRAGMENT_SHADER: Enum = 0x8B30;
pub const VERTEX_SHADER: Enum = 0x8B31;
pub const COMPILE_STATUS: Enum = 0x8B81;
pub const LINK_STATUS: Enum = 0x8B82;
pub const TEXTURE0: Enum = 0x84C0;
pub const VENDOR: Enum = 0x1F00;
pub const RENDERER: Enum = 0x1F01;
pub const VERSION: Enum = 0x1F02;

extern "C" {
    pub fn glViewport(x: i32, y: i32, w: i32, h: i32);
    pub fn glClearColor(r: f32, g: f32, b: f32, a: f32);
    pub fn glClear(mask: u32);
    pub fn glScissor(x: i32, y: i32, w: i32, h: i32);
    pub fn glEnable(cap: Enum);
    pub fn glDisable(cap: Enum);
    pub fn glBlendFunc(s: Enum, d: Enum);
    pub fn glCreateShader(kind: Enum) -> u32;
    pub fn glShaderSource(shader: u32, count: i32, src: *const *const c_char, len: *const i32);
    pub fn glCompileShader(shader: u32);
    pub fn glGetShaderiv(shader: u32, pname: Enum, out: *mut i32);
    pub fn glGetShaderInfoLog(shader: u32, max: i32, len: *mut i32, log: *mut c_char);
    pub fn glCreateProgram() -> u32;
    pub fn glAttachShader(program: u32, shader: u32);
    pub fn glBindAttribLocation(program: u32, index: u32, name: *const c_char);
    pub fn glLinkProgram(program: u32);
    pub fn glGetProgramiv(program: u32, pname: Enum, out: *mut i32);
    pub fn glGetProgramInfoLog(program: u32, max: i32, len: *mut i32, log: *mut c_char);
    pub fn glUseProgram(program: u32);
    pub fn glGetUniformLocation(program: u32, name: *const c_char) -> i32;
    pub fn glUniform1i(loc: i32, v: i32);
    pub fn glUniform2f(loc: i32, x: f32, y: f32);
    pub fn glGenBuffers(n: i32, out: *mut u32);
    pub fn glBindBuffer(target: Enum, buffer: u32);
    pub fn glBufferData(target: Enum, size: isize, data: *const c_void, usage: Enum);
    pub fn glEnableVertexAttribArray(index: u32);
    pub fn glVertexAttribPointer(index: u32, size: i32, kind: Enum, normalized: u8, stride: i32, offset: *const c_void);
    pub fn glGenTextures(n: i32, out: *mut u32);
    pub fn glDeleteTextures(n: i32, textures: *const u32);
    pub fn glBindTexture(target: Enum, texture: u32);
    pub fn glActiveTexture(unit: Enum);
    pub fn glTexParameteri(target: Enum, pname: Enum, value: i32);
    pub fn glPixelStorei(pname: Enum, value: i32);
    pub fn glTexImage2D(target: Enum, level: i32, internal: i32, w: i32, h: i32, border: i32, format: Enum, kind: Enum, data: *const c_void);
    pub fn glTexSubImage2D(target: Enum, level: i32, x: i32, y: i32, w: i32, h: i32, format: Enum, kind: Enum, data: *const c_void);
    pub fn glDrawElements(mode: Enum, count: i32, kind: Enum, indices: *const c_void);
    pub fn glReadPixels(x: i32, y: i32, w: i32, h: i32, format: Enum, kind: Enum, out: *mut c_void);
    pub fn glGetString(name: Enum) -> *const u8;
    pub fn glGetError() -> Enum;
}

pub fn string(name: Enum) -> String {
    unsafe {
        let p = glGetString(name);
        if p.is_null() {
            return String::new();
        }
        std::ffi::CStr::from_ptr(p as *const c_char).to_string_lossy().into_owned()
    }
}
