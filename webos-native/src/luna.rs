//! The television's service bus (Luna), as far as the player needs it: sending
//! a call and receiving its replies. A subscription keeps replying for as long
//! as the call lives. Everything that touches the bus runs on one thread of its
//! own; the app talks to that thread through channels. The libraries are looked
//! up at run time, so the same binary starts where there is no such bus.
use std::ffi::{c_char, c_int, c_ulong, c_void, CStr, CString};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

#[repr(C)]
struct LsError {
    error_code: c_int,
    message: *mut c_char,
    file: *const c_char,
    line: c_int,
    func: *const c_char,
    padding: *mut c_void,
    magic: c_ulong,
}

type Filter = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> bool;
type ErrorInit = unsafe extern "C" fn(*mut LsError) -> bool;
type ErrorFree = unsafe extern "C" fn(*mut LsError);
type Register = unsafe extern "C" fn(*const c_char, *mut *mut c_void, *mut LsError) -> bool;
type Attach = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut LsError) -> bool;
type Call = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, Filter, *mut c_void, *mut c_ulong, *mut LsError) -> bool;
type Payload = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type ContextNew = unsafe extern "C" fn() -> *mut c_void;
type Iterate = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

struct Api {
    error_init: ErrorInit,
    error_free: ErrorFree,
    call: Call,
    call_once: Call,
    payload: Payload,
    iterate: Iterate,
}

enum Cmd {
    Call { uri: String, payload: String, replies: Sender<String>, keep: bool },
}

pub struct Bus {
    tx: Sender<Cmd>,
}

unsafe fn sym<T: Copy>(lib: *mut c_void, name: &str) -> Result<T, String> {
    let c = CString::new(name).unwrap();
    let p = dlsym(lib, c.as_ptr());
    if p.is_null() {
        return Err(format!("no {name} on this device"));
    }
    Ok(std::mem::transmute_copy::<*mut c_void, T>(&p))
}

unsafe fn text_of(err: &LsError) -> String {
    if err.message.is_null() {
        "no reason given".into()
    } else {
        CStr::from_ptr(err.message).to_string_lossy().into_owned()
    }
}

/// Called by the bus for every reply: hands the reply's text to whoever made the call.
unsafe extern "C" fn on_reply(_sh: *mut c_void, msg: *mut c_void, ctx: *mut c_void) -> bool {
    let (tx, payload) = &*(ctx as *const (Sender<String>, Payload));
    let p = payload(msg);
    if !p.is_null() {
        let _ = tx.send(CStr::from_ptr(p).to_string_lossy().into_owned());
    }
    true
}

unsafe fn serve(name: String, ready: Sender<Result<(), String>>, rx: Receiver<Cmd>) {
    let setup = || -> Result<(Api, *mut c_void, *mut c_void), String> {
        let ls = dlopen(c"libluna-service2.so.3".as_ptr(), 2);
        let glib = dlopen(c"libglib-2.0.so.0".as_ptr(), 2);
        if ls.is_null() || glib.is_null() {
            return Err("no service bus on this device".into());
        }
        let api = Api { error_init: sym(ls, "LSErrorInit")?, error_free: sym(ls, "LSErrorFree")?, call: sym(ls, "LSCall")?, call_once: sym(ls, "LSCallOneReply")?, payload: sym(ls, "LSMessageGetPayload")?, iterate: sym(glib, "g_main_context_iteration")? };
        let (register, attach, context_new): (Register, Attach, ContextNew) = (sym(ls, "LSRegister")?, sym(ls, "LSGmainContextAttach")?, sym(glib, "g_main_context_new")?);
        let mut err: LsError = std::mem::zeroed();
        (api.error_init)(&mut err);
        let mut sh = std::ptr::null_mut();
        let c_name = CString::new(name.clone()).unwrap();
        if !register(c_name.as_ptr(), &mut sh, &mut err) {
            let why = format!("the bus refused the name {name}: {}", text_of(&err));
            (api.error_free)(&mut err);
            return Err(why);
        }
        let ctx = context_new();
        if !attach(sh, ctx, &mut err) {
            let why = format!("the bus would not attach: {}", text_of(&err));
            (api.error_free)(&mut err);
            return Err(why);
        }
        Ok((api, sh, ctx))
    };
    let (api, sh, ctx) = match setup() {
        Ok(parts) => {
            let _ = ready.send(Ok(()));
            parts
        }
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    loop {
        let mut worked = false;
        loop {
            match rx.try_recv() {
                Ok(Cmd::Call { uri, payload, replies, keep }) => {
                    worked = true;
                    let (c_uri, c_payload) = (CString::new(uri.clone()).unwrap_or_default(), CString::new(payload).unwrap_or_default());
                    // The sender lives as long as the call may reply (for a subscription: until the app ends).
                    let ctx_ptr = Box::into_raw(Box::new((replies.clone(), api.payload))) as *mut c_void;
                    let mut err: LsError = std::mem::zeroed();
                    (api.error_init)(&mut err);
                    let mut token: c_ulong = 0;
                    let call = if keep { api.call } else { api.call_once };
                    if !call(sh, c_uri.as_ptr(), c_payload.as_ptr(), on_reply, ctx_ptr, &mut token, &mut err) {
                        let _ = replies.send(serde_json::json!({ "returnValue": false, "errorText": format!("{uri}: {}", text_of(&err)) }).to_string());
                        (api.error_free)(&mut err);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
            }
        }
        while (api.iterate)(ctx, 0) != 0 {
            worked = true;
        }
        if !worked {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Bus {
    /// Joins the bus under `name`. Fails where there is no bus or the name is not this app's to use.
    pub fn open(name: &str) -> Result<Bus, String> {
        let (tx, rx) = channel();
        let (ready_tx, ready_rx) = channel();
        let name = name.to_string();
        std::thread::spawn(move || unsafe { serve(name, ready_tx, rx) });
        ready_rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "the bus did not answer".to_string())??;
        Ok(Bus { tx })
    }

    /// Sends a call. Its reply arrives on `replies`; with `keep`, so does every later one (a subscription).
    pub fn call(&self, uri: &str, payload: &str, replies: &Sender<String>, keep: bool) {
        let _ = self.tx.send(Cmd::Call { uri: uri.to_string(), payload: payload.to_string(), replies: replies.clone(), keep });
    }
}
