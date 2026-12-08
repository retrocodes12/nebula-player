// Link the system SDL2 and GLES2 by their sonames: on a TV these are LG's own
// builds from the firmware, on a computer the distribution's.
fn main() {
    let target = std::env::var("TARGET").unwrap_or_default();
    println!("cargo:rustc-link-arg=-l:libSDL2-2.0.so.0");
    println!("cargo:rustc-link-arg=-l:libGLESv2.so.2");
    if target.starts_with("armv7") {
        // The webOS sysroot is glibc 2.12, where clock_gettime still lives in librt.
        println!("cargo:rustc-link-arg=-lrt");
    }
}
