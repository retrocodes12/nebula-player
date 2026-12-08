//! The webOS toolchain links against glibc 2.12, which has no `getauxval` (it
//! arrived in 2.16). Rust's runtime and the TLS library both call it, so the
//! television build carries its own, read from /proc/self/auxv.
#[cfg(any(target_arch = "arm", test))]
use std::ffi::c_ulong;
#[cfg(target_arch = "arm")]
use std::ffi::{c_char, c_int, c_void};

#[cfg(target_arch = "arm")]
extern "C" {
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
}

/// Finds `kind` in a raw auxiliary vector: pairs of machine words, ended by a zero key.
#[cfg(any(target_arch = "arm", test))]
pub fn find(auxv: &[u8], kind: c_ulong) -> c_ulong {
    let word = std::mem::size_of::<c_ulong>();
    for pair in auxv.chunks_exact(word * 2) {
        let key = c_ulong::from_ne_bytes(pair[..word].try_into().unwrap());
        if key == 0 {
            break;
        }
        if key == kind {
            return c_ulong::from_ne_bytes(pair[word..].try_into().unwrap());
        }
    }
    0
}

/// # Safety
/// Called by C code and the Rust runtime with any key; unknown keys return 0.
#[cfg(target_arch = "arm")]
#[no_mangle]
pub unsafe extern "C" fn getauxval(kind: c_ulong) -> c_ulong {
    let fd = open(c"/proc/self/auxv".as_ptr(), 0);
    if fd < 0 {
        return 0;
    }
    let mut buf = [0u8; 1024];
    let mut len = 0;
    while len < buf.len() {
        let n = read(fd, buf[len..].as_mut_ptr() as *mut c_void, buf.len() - len);
        if n <= 0 {
            break;
        }
        len += n as usize;
    }
    close(fd);
    find(&buf[..len], kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(v: &[(c_ulong, c_ulong)]) -> Vec<u8> {
        v.iter().flat_map(|(k, val)| [k.to_ne_bytes(), val.to_ne_bytes()].concat()).collect()
    }

    #[test]
    fn finds_a_key_and_stops_at_the_end_mark() {
        let auxv = pairs(&[(6, 4096), (16, 0xabc), (0, 0), (51, 7)]);
        assert_eq!(find(&auxv, 16), 0xabc);
        assert_eq!(find(&auxv, 6), 4096);
        assert_eq!(find(&auxv, 51), 0); // after the end mark
        assert_eq!(find(&auxv, 99), 0);
    }

    #[test]
    fn reads_this_process() {
        // AT_PAGESZ = 6 is in every Linux process's vector.
        let auxv = std::fs::read("/proc/self/auxv").unwrap();
        assert!(find(&auxv, 6) >= 4096);
    }
}
