//! The player's other way in: a DASH stream handed to the TV's decoders frame
//! by frame (`crate::fed`), drawn on the same kind of video layer.
use super::*;

impl Player {
    /// Plays the frames a DASH session makes, handed to the TV's decoders one by one (the way its browser plays DASH).
    pub fn open_fed(session: &crate::dash::Session, screen: (i32, i32)) -> Result<Player, String> {
        unsafe extern "C" fn nothing(_: *const c_char) {}
        let (mut window_id, mut export_destroy, mut place): (CString, ExportDestroy, _) = (CString::default(), nothing, None);
        // A computer has no video layer to ask for: its stand-in player plays without one.
        if std::env::var_os("NEBULA_FEED_FAKE").is_none() {
            unsafe {
                let sdl = std::ptr::null_mut();
                let export_create: ExportCreate = symbol(sdl, "SDL_webOSCreateExportedWindow").map_err(|_| "no media player on this device".to_string())?;
                let export_set: ExportSet = symbol(sdl, "SDL_webOSSetExportedWindow")?;
                export_destroy = symbol(sdl, "SDL_webOSDestroyExportedWindow")?;
                let id = export_create(EXPORT_VIDEO);
                if id.is_null() {
                    return Err("the TV gave no video layer".into());
                }
                (window_id, place) = (CStr::from_ptr(id).to_owned(), Some((export_set, screen.0, screen.1)));
            }
        }
        let Some(fed) = crate::fed::Fed::open(session, &window_id.to_string_lossy()) else {
            unsafe { export_destroy(window_id.as_ptr()) };
            return Err("the TV's frame-fed player did not open".into());
        };
        let player = Player { kind: Kind::Fed(fed), url: String::new(), window_id, export_destroy, place };
        player.put_in_place();
        Ok(player)
    }

    /// Tells the window system where the picture goes: the whole screen.
    pub(super) fn put_in_place(&self) {
        self.size_picture("fit", None);
    }

    /// Settings › Picture size (the web player's Fit, Fill and Stretch). Fit is the whole screen as it has
    /// always been placed; Fill crops the picture's middle to the screen's shape, Stretch gives all of it to
    /// all of the screen (both need the picture's size in pixels, from the TV's own report).
    pub fn size_picture(&self, mode: &str, video: Option<(u32, u32)>) {
        let Some((set, w, h)) = self.place else { return };
        let whole = Rect { x: 0, y: 0, w, h };
        let src = match (mode, video.filter(|(vw, vh)| *vw > 0 && *vh > 0)) {
            ("fill", Some((vw, vh))) => {
                let (vw, vh) = (vw as i64, vh as i64);
                // The largest part of the picture with the screen's proportions, from its middle.
                let (cw, ch) = if vw * h as i64 > vh * w as i64 { (vh * w as i64 / h as i64, vh) } else { (vw, vw * h as i64 / w as i64) };
                Rect { x: ((vw - cw) / 2) as i32, y: ((vh - ch) / 2) as i32, w: cw as i32, h: ch as i32 }
            }
            ("stretch", Some((vw, vh))) => Rect { x: 0, y: 0, w: vw as i32, h: vh as i32 },
            _ => Rect { x: 0, y: 0, w, h },
        };
        let placed = unsafe { set(self.window_id.as_ptr(), &src, &whole) };
        crate::log(&format!("media: video layer {} placed {mode} {}x{} of the picture -> {w}x{h}: {placed}", self.window_id.to_string_lossy(), src.w, src.h));
    }
}
