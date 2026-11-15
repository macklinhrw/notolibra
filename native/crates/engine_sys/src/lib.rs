//! Hand-written bindings to NotolibraEngine's C API, `include/ne_engine.h`
//! (a snapshot of the engine repository's `api/ne_engine.h`; the engine
//! revision is in `native/ENGINE_VERSION`). The layout test compiles a small
//! C program against the header and compares every struct's size and field
//! offsets with these definitions.
//!
//! The framework is loaded at run time ([`Api::load`]) rather than linked:
//! the app starts without it (browser panes then stay empty), and the plan
//! ships the engine as a downloaded component (plan.md §5.7).
//!
//! Every function must be called on the main thread, and every callback
//! arrives there (the header's rules), except where a declaration says
//! otherwise.
#![allow(non_camel_case_types)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The API version this crate was written against (`NE_API_VERSION`).
pub const NE_API_VERSION: i32 = 1;

#[repr(C)]
pub struct ne_app {
    _private: [u8; 0],
}
#[repr(C)]
pub struct ne_profile {
    _private: [u8; 0],
}
#[repr(C)]
pub struct ne_window {
    _private: [u8; 0],
}
#[repr(C)]
pub struct ne_tab {
    _private: [u8; 0],
}

pub type ne_request_id = u64;
pub type ne_frame_id = i64;

pub type ne_status = c_int;
pub const NE_OK: ne_status = 0;
pub const NE_ERR_INVALID_ARGUMENT: ne_status = 1;
pub const NE_ERR_WRONG_THREAD: ne_status = 2;
pub const NE_ERR_NOT_INITIALIZED: ne_status = 3;
pub const NE_ERR_API_VERSION: ne_status = 4;
pub const NE_ERR_GONE: ne_status = 5;
pub const NE_ERR_UNSUPPORTED: ne_status = 6;
pub const NE_ERR_FAILED: ne_status = 7;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ne_string_view {
    pub data: *const c_char,
    pub length: usize,
}

impl ne_string_view {
    /// Borrows `text` for the duration of a call.
    pub fn new(text: &str) -> Self {
        Self { data: text.as_ptr() as *const c_char, length: text.len() }
    }

    pub const EMPTY: ne_string_view = ne_string_view { data: std::ptr::null(), length: 0 };

    /// The text, lossily decoded.
    ///
    /// # Safety
    /// `data` must address `length` readable bytes (the engine's strings are
    /// valid for the duration of the callback they're passed to).
    pub unsafe fn to_string_lossy(&self) -> String {
        if self.data.is_null() || self.length == 0 {
            return String::new();
        }
        // SAFETY: per the caller.
        let bytes = unsafe { std::slice::from_raw_parts(self.data as *const u8, self.length) };
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ne_rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
pub struct ne_app_config {
    pub size: usize,
    pub api_version: i32,
    pub framework_dir: ne_string_view,
    pub user_data_dir: ne_string_view,
    pub locale: ne_string_view,
    pub keychain_service: ne_string_view,
    pub argc: i32,
    pub argv: *const *const c_char,
    /// Where PDFs main frames open are saved (`ne_pdf_event`); empty: they
    /// download.
    pub pdf_directory: ne_string_view,
}

pub type ne_pump_wakeup_fn = Option<unsafe extern "C" fn(user_data: *mut c_void, delay_ms: i64)>;

pub type ne_terminate_reply = c_int;
pub const NE_TERMINATE_CANCEL: ne_terminate_reply = 0;
pub const NE_TERMINATE_NOW: ne_terminate_reply = 1;
pub const NE_TERMINATE_LATER: ne_terminate_reply = 2;
pub type ne_terminate_fn = Option<unsafe extern "C" fn(user_data: *mut c_void, reply: ne_terminate_reply)>;

pub type ne_profile_open_fn = Option<unsafe extern "C" fn(user_data: *mut c_void, status: ne_status, profile: *mut ne_profile)>;

#[repr(C)]
pub struct ne_tab_config {
    pub size: usize,
    pub url: ne_string_view,
    pub background: bool,
    /// The page's base background (what a page without one draws).
    pub background_color_argb: u32,
    /// The app's surface colour: the views' background, about:blank's and
    /// error pages' (`ne_tab_set_surface_color`).
    pub surface_color_argb: u32,
}

pub type ne_find_flags = u32;
pub const NE_FIND_FORWARD: u32 = 1 << 0;
pub const NE_FIND_MATCH_CASE: u32 = 1 << 1;
pub const NE_FIND_NEXT: u32 = 1 << 2;

pub type ne_eval_reason = c_int;
pub const NE_EVAL_APP_FEATURE: ne_eval_reason = 0;
pub const NE_EVAL_USER_REQUEST: ne_eval_reason = 1;
pub const NE_EVAL_TEST: ne_eval_reason = 2;

pub type ne_eval_fn = Option<unsafe extern "C" fn(user_data: *mut c_void, status: ne_status, result_json: *const c_char)>;

pub type ne_world = c_int;
pub const NE_WORLD_MAIN: ne_world = 0;
pub const NE_WORLD_APP: ne_world = 1;

pub type ne_frame_fn = Option<unsafe extern "C" fn(user_data: *mut c_void, frame: ne_frame_id, url: ne_string_view, is_main: bool)>;

pub type ne_surface_kind = c_int;
pub const NE_SURFACE_IOSURFACE: ne_surface_kind = 1;
pub const NE_SURFACE_DXGI_HANDLE: ne_surface_kind = 2;
pub const NE_SURFACE_DMABUF: ne_surface_kind = 3;

#[repr(C)]
pub struct ne_frame {
    pub size: usize,
    pub frame_id: u64,
    pub kind: ne_surface_kind,
    pub surface: *mut c_void,
    pub pixel_width: i32,
    pub pixel_height: i32,
    pub scale_factor: f64,
    pub content_rect: ne_rect,
    pub capture_time_us: i64,
}

#[repr(C)]
pub struct ne_presenter {
    pub size: usize,
    pub user_data: *mut c_void,
    pub on_frame: Option<unsafe extern "C" fn(user_data: *mut c_void, frame: *const ne_frame)>,
    pub on_first_paint: Option<unsafe extern "C" fn(user_data: *mut c_void, background_color_argb: u32)>,
    pub on_cursor: Option<unsafe extern "C" fn(user_data: *mut c_void, cursor_kind: i32)>,
    pub on_scroll: Option<unsafe extern "C" fn(user_data: *mut c_void, x: f64, y: f64, content_width: f64, content_height: f64)>,
    pub on_background_color: Option<unsafe extern "C" fn(user_data: *mut c_void, background_color_argb: u32)>,
    pub on_text_input_state: Option<unsafe extern "C" fn(user_data: *mut c_void, kind: i32, flags: u32)>,
    pub on_ime_cancel: Option<unsafe extern "C" fn(user_data: *mut c_void)>,
    pub on_tooltip: Option<unsafe extern "C" fn(user_data: *mut c_void, text: ne_string_view)>,
}

/// `on_cursor`'s kinds (Chromium's `ui::mojom::CursorType`).
pub mod cursor {
    pub const POINTER: i32 = 0;
    pub const CROSS: i32 = 1;
    pub const HAND: i32 = 2;
    pub const IBEAM: i32 = 3;
    pub const WAIT: i32 = 4;
    pub const HELP: i32 = 5;
    pub const EAST_RESIZE: i32 = 6;
    pub const NORTH_RESIZE: i32 = 7;
    pub const NORTH_EAST_RESIZE: i32 = 8;
    pub const NORTH_WEST_RESIZE: i32 = 9;
    pub const SOUTH_RESIZE: i32 = 10;
    pub const SOUTH_EAST_RESIZE: i32 = 11;
    pub const SOUTH_WEST_RESIZE: i32 = 12;
    pub const WEST_RESIZE: i32 = 13;
    pub const NORTH_SOUTH_RESIZE: i32 = 14;
    pub const EAST_WEST_RESIZE: i32 = 15;
    pub const NORTH_EAST_SOUTH_WEST_RESIZE: i32 = 16;
    pub const NORTH_WEST_SOUTH_EAST_RESIZE: i32 = 17;
    pub const COLUMN_RESIZE: i32 = 18;
    pub const ROW_RESIZE: i32 = 19;
    pub const MOVE: i32 = 29;
    pub const VERTICAL_TEXT: i32 = 30;
    pub const CELL: i32 = 31;
    pub const CONTEXT_MENU: i32 = 32;
    pub const ALIAS: i32 = 33;
    pub const PROGRESS: i32 = 34;
    pub const NO_DROP: i32 = 35;
    pub const COPY: i32 = 36;
    pub const NONE: i32 = 37;
    pub const NOT_ALLOWED: i32 = 38;
    pub const ZOOM_IN: i32 = 39;
    pub const ZOOM_OUT: i32 = 40;
    pub const GRAB: i32 = 41;
    pub const GRABBING: i32 = 42;
    pub const CUSTOM: i32 = 45;
}

pub const NE_TEXT_INPUT_NONE: i32 = 0;
pub const NE_TEXT_INPUT_TEXT: i32 = 1;
pub const NE_TEXT_INPUT_PASSWORD: i32 = 2;

pub type ne_input_kind = c_int;
pub const NE_INPUT_MOUSE_DOWN: ne_input_kind = 1;
pub const NE_INPUT_MOUSE_UP: ne_input_kind = 2;
pub const NE_INPUT_MOUSE_MOVE: ne_input_kind = 3;
pub const NE_INPUT_MOUSE_LEAVE: ne_input_kind = 4;
pub const NE_INPUT_WHEEL: ne_input_kind = 5;
pub const NE_INPUT_KEY_DOWN: ne_input_kind = 6;
pub const NE_INPUT_KEY_UP: ne_input_kind = 7;
pub const NE_INPUT_CHAR: ne_input_kind = 8;
/// A trackpad pinch: `phase` 1 begin, 2 update by the factor in `delta_x`, 3 end.
pub const NE_INPUT_PINCH: ne_input_kind = 9;

pub const NE_MODIFIER_SHIFT: u32 = 1;
pub const NE_MODIFIER_CONTROL: u32 = 2;
pub const NE_MODIFIER_ALT: u32 = 4;
pub const NE_MODIFIER_COMMAND: u32 = 8;

/// blink's wheel phases (`WebMouseWheelEvent::Phase`).
pub const NE_PHASE_BEGAN: i32 = 1;
pub const NE_PHASE_CHANGED: i32 = 4;
pub const NE_PHASE_ENDED: i32 = 8;
pub const NE_PHASE_CANCELLED: i32 = 16;
pub const NE_PHASE_MAY_BEGIN: i32 = 32;

#[repr(C)]
pub struct ne_input_event {
    pub size: usize,
    pub kind: ne_input_kind,
    pub modifiers: u32,
    pub x: f64,
    pub y: f64,
    pub button: i32,
    pub click_count: i32,
    pub delta_x: f64,
    pub delta_y: f64,
    pub precise: bool,
    pub phase: i32,
    pub native_key_code: i32,
    pub text: ne_string_view,
    pub momentum_phase: i32,
    pub unmodified_text: ne_string_view,
    pub flags: u32,
}

/// `ne_input_event::flags`: the app sends the key's text itself.
pub const NE_INPUT_FLAG_NO_CHAR: u32 = 1;

impl Default for ne_input_event {
    fn default() -> Self {
        ne_input_event {
            size: size_of::<ne_input_event>(),
            kind: 0,
            modifiers: 0,
            x: 0.,
            y: 0.,
            button: 0,
            click_count: 0,
            delta_x: 0.,
            delta_y: 0.,
            precise: false,
            phase: 0,
            native_key_code: 0,
            text: ne_string_view::EMPTY,
            momentum_phase: 0,
            unmodified_text: ne_string_view::EMPTY,
            flags: 0,
        }
    }
}

pub type ne_edit_command = c_int;
pub const NE_EDIT_UNDO: ne_edit_command = 1;
pub const NE_EDIT_REDO: ne_edit_command = 2;
pub const NE_EDIT_CUT: ne_edit_command = 3;
pub const NE_EDIT_COPY: ne_edit_command = 4;
pub const NE_EDIT_PASTE: ne_edit_command = 5;
pub const NE_EDIT_PASTE_AND_MATCH_STYLE: ne_edit_command = 6;
pub const NE_EDIT_SELECT_ALL: ne_edit_command = 7;
pub const NE_EDIT_DELETE: ne_edit_command = 8;

pub type ne_ui_request_kind = c_int;
pub const NE_UI_JS_ALERT: ne_ui_request_kind = 1;
pub const NE_UI_JS_CONFIRM: ne_ui_request_kind = 2;
pub const NE_UI_JS_PROMPT: ne_ui_request_kind = 3;
pub const NE_UI_JS_BEFOREUNLOAD: ne_ui_request_kind = 4;
pub const NE_UI_PERMISSION: ne_ui_request_kind = 5;
pub const NE_UI_CONTEXT_MENU: ne_ui_request_kind = 6;
pub const NE_UI_FILE_CHOOSER: ne_ui_request_kind = 7;
pub const NE_UI_SELECT_POPUP: ne_ui_request_kind = 8;
pub const NE_UI_HTTP_AUTH: ne_ui_request_kind = 9;
pub const NE_UI_CERTIFICATE_ERROR: ne_ui_request_kind = 10;
pub const NE_UI_EXTERNAL_PROTOCOL: ne_ui_request_kind = 11;
pub const NE_UI_DOWNLOAD: ne_ui_request_kind = 12;
pub const NE_UI_NEW_TAB: ne_ui_request_kind = 13;

pub const NE_MENU_ITEM_COMMAND: i32 = 0;
pub const NE_MENU_ITEM_CHECKABLE: i32 = 1;
pub const NE_MENU_ITEM_GROUP: i32 = 2;
pub const NE_MENU_ITEM_SEPARATOR: i32 = 3;
pub const NE_MENU_ITEM_SUBMENU: i32 = 4;

#[repr(C)]
pub struct ne_menu_item {
    pub command_id: i32,
    pub label: ne_string_view,
    pub enabled: bool,
    pub checked: bool,
    pub submenu_index: i32,
    pub kind: i32,
    pub tooltip: ne_string_view,
}

#[repr(C)]
pub struct ne_ui_request {
    pub size: usize,
    pub id: ne_request_id,
    pub kind: ne_ui_request_kind,
    pub tab: *mut ne_tab,
    pub origin: ne_string_view,
    pub message: ne_string_view,
    pub detail: ne_string_view,
    pub anchor: ne_rect,
    pub items: *const ne_menu_item,
    pub item_count: usize,
    pub selected_index: i32,
    pub multiple: bool,
    pub url: ne_string_view,
    pub src_url: ne_string_view,
    pub new_tab: *mut ne_tab,
    pub disposition: i32,
    pub file_mode: i32,
    pub media_type: i32,
    pub is_editable: bool,
    pub can_proceed: bool,
    pub total_bytes: i64,
    pub download_id: u64,
    pub mime_type: ne_string_view,
}

pub const NE_DISPOSITION_FOREGROUND_TAB: i32 = 1;
pub const NE_DISPOSITION_BACKGROUND_TAB: i32 = 2;
pub const NE_DISPOSITION_POPUP: i32 = 3;
pub const NE_DISPOSITION_WINDOW: i32 = 4;

pub const NE_FILE_OPEN: i32 = 0;
pub const NE_FILE_OPEN_MULTIPLE: i32 = 1;
pub const NE_FILE_OPEN_FOLDER: i32 = 2;
pub const NE_FILE_SAVE: i32 = 3;

pub const NE_MEDIA_NONE: i32 = 0;
pub const NE_MEDIA_IMAGE: i32 = 1;
pub const NE_MEDIA_VIDEO: i32 = 2;
pub const NE_MEDIA_AUDIO: i32 = 3;

/// `ne_tab_media_control`'s controls (`ne_media_control`).
pub const NE_MEDIA_PAUSE: i32 = 1;
pub const NE_MEDIA_RESUME: i32 = 2;
pub const NE_MEDIA_CANVAS: i32 = 4;
pub const NE_MEDIA_OTHER: i32 = 5;

/// The context menu's commands (`ne_context_command`).
pub mod context {
    pub const BACK: i32 = 1;
    pub const FORWARD: i32 = 2;
    pub const RELOAD: i32 = 3;
    pub const OPEN_LINK_IN_NEW_TAB: i32 = 10;
    pub const COPY_LINK: i32 = 11;
    pub const SAVE_LINK: i32 = 12;
    pub const COPY_IMAGE: i32 = 20;
    pub const COPY_IMAGE_URL: i32 = 21;
    pub const SAVE_IMAGE: i32 = 22;
    pub const OPEN_IMAGE_IN_NEW_TAB: i32 = 23;
    pub const UNDO: i32 = 30;
    pub const REDO: i32 = 31;
    pub const CUT: i32 = 32;
    pub const COPY: i32 = 33;
    pub const PASTE: i32 = 34;
    pub const SELECT_ALL: i32 = 35;
    pub const PASTE_AND_MATCH_STYLE: i32 = 36;
}

pub const NE_DOWNLOAD_IN_PROGRESS: i32 = 0;
pub const NE_DOWNLOAD_COMPLETE: i32 = 1;
pub const NE_DOWNLOAD_CANCELLED: i32 = 2;
pub const NE_DOWNLOAD_INTERRUPTED: i32 = 3;

pub type ne_load_event_kind = i32;
pub const NE_LOAD_NAVIGATION_STARTED: ne_load_event_kind = 1;
pub const NE_LOAD_COMMITTED: ne_load_event_kind = 2;
pub const NE_LOAD_FINISHED: ne_load_event_kind = 3;

/// `on_renderer_gone`'s reasons.
pub const NE_RENDERER_CRASHED: i32 = 1;
pub const NE_RENDERER_KILLED: i32 = 2;
pub const NE_RENDERER_OUT_OF_MEMORY: i32 = 3;
pub const NE_RENDERER_LAUNCH_FAILED: i32 = 4;
pub const NE_RENDERER_OTHER: i32 = 5;

/// `ne_pdf_event`'s kinds (the header documents the sequence).
pub const NE_PDF_STARTED: i32 = 1;
pub const NE_PDF_PROGRESS: i32 = 2;
pub const NE_PDF_FINISHED: i32 = 3;
pub const NE_PDF_COMMITTED: i32 = 4;

/// A PDF a tab's main frame opened (`on_pdf`).
#[repr(C)]
pub struct ne_pdf_event {
    pub size: usize,
    pub kind: i32,
    pub pdf_id: u64,
    /// `NE_DOWNLOAD_*`.
    pub state: i32,
    pub received_bytes: i64,
    /// -1 if unknown.
    pub total_bytes: i64,
    pub url: ne_string_view,
    pub path: ne_string_view,
    pub file_name: ne_string_view,
}

#[repr(C)]
pub struct ne_ui_delegate {
    pub size: usize,
    pub user_data: *mut c_void,
    pub on_request: Option<unsafe extern "C" fn(user_data: *mut c_void, request: *const ne_ui_request)>,
    pub on_cancel: Option<unsafe extern "C" fn(user_data: *mut c_void, id: ne_request_id)>,
    pub on_navigation_state: Option<
        unsafe extern "C" fn(
            user_data: *mut c_void,
            tab: *mut ne_tab,
            url: ne_string_view,
            title: ne_string_view,
            loading: bool,
            can_go_back: bool,
            can_go_forward: bool,
        ),
    >,
    pub on_find_result:
        Option<unsafe extern "C" fn(user_data: *mut c_void, tab: *mut ne_tab, ordinal: i32, match_count: i32, final_update: bool)>,
    pub on_console_message: Option<
        unsafe extern "C" fn(
            user_data: *mut c_void,
            tab: *mut ne_tab,
            frame: ne_frame_id,
            level: i32,
            message: ne_string_view,
            source: ne_string_view,
            line: i32,
        ) -> bool,
    >,
    pub on_load_event: Option<
        unsafe extern "C" fn(user_data: *mut c_void, tab: *mut ne_tab, frame: ne_frame_id, is_main: bool, kind: i32, url: ne_string_view),
    >,
    pub on_download_updated: Option<
        unsafe extern "C" fn(
            user_data: *mut c_void,
            download_id: u64,
            state: i32,
            received_bytes: i64,
            total_bytes: i64,
            path: ne_string_view,
        ),
    >,
    pub on_favicon:
        Option<unsafe extern "C" fn(user_data: *mut c_void, tab: *mut ne_tab, icon_url: ne_string_view, png: *const u8, png_size: usize)>,
    /// The main frame's renderer went away (`NE_RENDERER_*`).
    pub on_renderer_gone: Option<unsafe extern "C" fn(user_data: *mut c_void, tab: *mut ne_tab, reason: i32)>,
    pub on_pdf: Option<unsafe extern "C" fn(user_data: *mut c_void, tab: *mut ne_tab, event: *const ne_pdf_event)>,
}

#[repr(C)]
pub struct ne_ui_response {
    pub size: usize,
    pub accept: bool,
    pub text: ne_string_view,
    pub secret: ne_string_view,
    pub command_id: i32,
    pub paths: *const ne_string_view,
    pub path_count: usize,
    pub remember: bool,
}

impl Default for ne_ui_response {
    fn default() -> Self {
        ne_ui_response {
            size: size_of::<ne_ui_response>(),
            accept: false,
            text: ne_string_view::EMPTY,
            secret: ne_string_view::EMPTY,
            command_id: 0,
            paths: std::ptr::null(),
            path_count: 0,
            remember: false,
        }
    }
}

pub const NE_FILTER_ALLOW: i32 = 0;
pub const NE_FILTER_BLOCK: i32 = 1;
pub const NE_FILTER_RESPOND: i32 = 2;

#[repr(C)]
pub struct ne_request_info {
    pub size: usize,
    pub tab_id: u64,
    pub url: ne_string_view,
    pub initiator: ne_string_view,
    pub resource_type: ne_string_view,
    pub method: ne_string_view,
}

#[repr(C)]
pub struct ne_filter_response {
    pub size: usize,
    pub mime_type: ne_string_view,
    pub body: *const u8,
    pub body_size: usize,
}

/// Called on the engine's IO thread.
pub type ne_request_filter_fn =
    Option<unsafe extern "C" fn(user_data: *mut c_void, request: *const ne_request_info, out_response: *mut ne_filter_response) -> i32>;

pub type ne_document_start_fn = Option<
    unsafe extern "C" fn(
        user_data: *mut c_void,
        tab: *mut ne_tab,
        frame: ne_frame_id,
        frame_url: ne_string_view,
        top_url: ne_string_view,
        is_main: bool,
    ) -> *const c_char,
>;

pub type ne_feature = c_int;
pub const NE_FEATURE_AD_BLOCK: ne_feature = 1;
pub const NE_FEATURE_DARK_MODE: ne_feature = 2;

pub type ne_cookie_same_site = c_int;
pub const NE_COOKIE_SAME_SITE_UNSPECIFIED: ne_cookie_same_site = 0;
pub const NE_COOKIE_SAME_SITE_NONE: ne_cookie_same_site = 1;
pub const NE_COOKIE_SAME_SITE_LAX: ne_cookie_same_site = 2;
pub const NE_COOKIE_SAME_SITE_STRICT: ne_cookie_same_site = 3;

pub type ne_cookie_source_scheme = c_int;
pub const NE_COOKIE_SCHEME_UNSET: ne_cookie_source_scheme = 0;
pub const NE_COOKIE_SCHEME_NON_SECURE: ne_cookie_source_scheme = 1;
pub const NE_COOKIE_SCHEME_SECURE: ne_cookie_source_scheme = 2;

/// One cookie to import (`ne_profile_import_cookies`). Times are
/// microseconds since the Unix epoch, 0 unknown; `expiry_us` 0 is a session
/// cookie. A leading dot in `domain` makes a domain cookie.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ne_cookie {
    pub size: usize,
    pub name: ne_string_view,
    pub value: ne_string_view,
    pub domain: ne_string_view,
    pub path: ne_string_view,
    pub creation_us: i64,
    pub expiry_us: i64,
    pub last_access_us: i64,
    pub last_update_us: i64,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: i32,
    pub source_scheme: i32,
    /// A CHIPS cookie's top-level site; empty: not partitioned.
    pub partition_site: ne_string_view,
    pub partition_cross_site_ancestor: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ne_cookie_import_result {
    pub size: usize,
    pub added: u64,
    pub updated: u64,
    pub unchanged: u64,
    pub kept_newer: u64,
    pub expired: u64,
    pub invalid: u64,
    pub refused: u64,
}

pub type ne_cookie_import_fn =
    Option<unsafe extern "C" fn(user_data: *mut c_void, status: ne_status, result: *const ne_cookie_import_result)>;

/// A DOMString's UTF-16 code units.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ne_utf16_view {
    pub data: *const u16,
    pub length: usize,
}

impl ne_utf16_view {
    /// Borrows `units` for the duration of a call.
    pub fn new(units: &[u16]) -> Self {
        Self { data: units.as_ptr(), length: units.len() }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ne_storage_item {
    pub key: ne_utf16_view,
    pub value: ne_utf16_view,
}

/// One origin's local storage to import (`ne_profile_import_local_storage`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ne_storage_origin {
    pub size: usize,
    pub origin: ne_string_view,
    pub items: *const ne_storage_item,
    pub item_count: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ne_storage_import_result {
    pub size: usize,
    pub origins: u64,
    pub added: u64,
    pub updated: u64,
    pub unchanged: u64,
    pub kept: u64,
    pub refused: u64,
    pub invalid_origins: u64,
}

pub type ne_storage_import_fn =
    Option<unsafe extern "C" fn(user_data: *mut c_void, status: ne_status, result: *const ne_storage_import_result)>;

macro_rules! api {
    ($( $name:ident : fn($($arg:ident : $ty:ty),* $(,)?) $(-> $ret:ty)? ;)*
     @optional { $( $opt:ident : fn($($oarg:ident : $oty:ty),* $(,)?) $(-> $oret:ty)? ;)* }) => {
        /// The engine's functions, resolved from the loaded framework. The
        /// optional ones are those an engine built before them lacks.
        #[allow(clippy::type_complexity)]
        pub struct Api {
            $( pub $name: unsafe extern "C" fn($($ty),*) $(-> $ret)?, )*
            $( pub $opt: Option<unsafe extern "C" fn($($oty),*) $(-> $oret)?>, )*
            /// The framework that was loaded.
            pub framework: PathBuf,
        }

        impl Api {
            /// Resolves every function from `handle`, failing on the first missing one.
            unsafe fn resolve(handle: *mut c_void, framework: PathBuf) -> Result<Api, String> {
                Ok(Api {
                    $( $name: {
                        let symbol = concat!(stringify!($name), "\0");
                        // SAFETY: a live dlopen handle and a NUL-terminated name.
                        let pointer = unsafe { dlsym(handle, symbol.as_ptr() as *const c_char) };
                        if pointer.is_null() {
                            return Err(format!("{} lacks {}", framework.display(), stringify!($name)));
                        }
                        // SAFETY: the symbol has this signature in ne_engine.h.
                        unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($ty),*) $(-> $ret)?>(pointer) }
                    }, )*
                    $( $opt: {
                        let symbol = concat!(stringify!($opt), "\0");
                        // SAFETY: a live dlopen handle and a NUL-terminated name.
                        let pointer = unsafe { dlsym(handle, symbol.as_ptr() as *const c_char) };
                        // SAFETY: the symbol, when present, has this signature in ne_engine.h.
                        (!pointer.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($oty),*) $(-> $oret)?>(pointer) })
                    }, )*
                    framework,
                })
            }
        }
    };
}

api! {
    ne_api_version: fn() -> i32;
    ne_chromium_version: fn() -> *const c_char;
    ne_app_init: fn(config: *const ne_app_config, out_app: *mut *mut ne_app) -> ne_status;
    ne_app_attach_run_loop: fn(app: *mut ne_app) -> ne_status;
    ne_app_pump: fn(app: *mut ne_app) -> i64;
    ne_app_set_pump_wakeup: fn(app: *mut ne_app, f: ne_pump_wakeup_fn, user_data: *mut c_void);
    ne_app_try_terminate: fn(app: *mut ne_app, done: ne_terminate_fn, user_data: *mut c_void) -> ne_terminate_reply;
    ne_profile_open: fn(app: *mut ne_app, relative_path: ne_string_view, done: ne_profile_open_fn, user_data: *mut c_void);
    ne_profile_close: fn(profile: *mut ne_profile);
    ne_window_create: fn(profile: *mut ne_profile, native_window: *mut c_void, out_window: *mut *mut ne_window) -> ne_status;
    ne_window_destroy: fn(window: *mut ne_window);
    ne_tab_create: fn(window: *mut ne_window, config: *const ne_tab_config, out_tab: *mut *mut ne_tab) -> ne_status;
    ne_tab_close: fn(tab: *mut ne_tab);
    ne_tab_load: fn(tab: *mut ne_tab, url: ne_string_view);
    ne_tab_go_back: fn(tab: *mut ne_tab);
    ne_tab_go_forward: fn(tab: *mut ne_tab);
    ne_tab_reload: fn(tab: *mut ne_tab, bypass_cache: bool);
    ne_tab_stop: fn(tab: *mut ne_tab);
    ne_tab_set_zoom: fn(tab: *mut ne_tab, factor: f64);
    ne_tab_set_visible: fn(tab: *mut ne_tab, visible: bool);
    ne_tab_set_surface_color: fn(tab: *mut ne_tab, argb: u32);
    ne_tab_discard: fn(tab: *mut ne_tab);
    ne_tab_find: fn(tab: *mut ne_tab, text: ne_string_view, flags: u32);
    ne_tab_stop_finding: fn(tab: *mut ne_tab, keep_selection: bool);
    ne_tab_eval: fn(tab: *mut ne_tab, script: ne_string_view, reason: ne_eval_reason, done: ne_eval_fn, user_data: *mut c_void);
    ne_tab_eval_in_frame: fn(tab: *mut ne_tab, frame: ne_frame_id, script: ne_string_view, world: ne_world, done: ne_eval_fn, user_data: *mut c_void);
    ne_tab_for_each_frame: fn(tab: *mut ne_tab, f: ne_frame_fn, user_data: *mut c_void);
    ne_tab_set_presenter: fn(tab: *mut ne_tab, presenter: *const ne_presenter);
    ne_tab_set_view_size: fn(tab: *mut ne_tab, width: f64, height: f64, scale_factor: f64);
    ne_tab_release_frame: fn(tab: *mut ne_tab, frame_id: u64);
    ne_tab_send_input: fn(tab: *mut ne_tab, event: *const ne_input_event);
    ne_tab_set_focus: fn(tab: *mut ne_tab, focused: bool);
    ne_tab_edit: fn(tab: *mut ne_tab, command: ne_edit_command);
    ne_tab_ime_set_composition: fn(tab: *mut ne_tab, text: ne_string_view, selection_start: i32, selection_end: i32, replace_start: i32, replace_end: i32);
    ne_tab_ime_commit: fn(tab: *mut ne_tab, text: ne_string_view, replace_start: i32, replace_end: i32);
    ne_tab_ime_finish: fn(tab: *mut ne_tab);
    ne_tab_ime_cancel: fn(tab: *mut ne_tab);
    ne_tab_ime_caret_rect: fn(tab: *mut ne_tab, out_rect: *mut ne_rect) -> bool;
    ne_tab_get_zoom: fn(tab: *mut ne_tab) -> f64;
    ne_download_cancel: fn(app: *mut ne_app, download_id: u64);
    ne_tab_id: fn(tab: *mut ne_tab) -> u64;
    ne_app_set_request_filter: fn(app: *mut ne_app, f: ne_request_filter_fn, user_data: *mut c_void);
    ne_app_set_document_start: fn(app: *mut ne_app, f: ne_document_start_fn, user_data: *mut c_void);
    ne_app_set_ui_delegate: fn(app: *mut ne_app, delegate: *const ne_ui_delegate);
    ne_ui_respond: fn(app: *mut ne_app, id: ne_request_id, response: *const ne_ui_response);
    ne_profile_set_feature: fn(profile: *mut ne_profile, feature: ne_feature, enabled: bool);
    ne_profile_set_site_feature: fn(profile: *mut ne_profile, host: ne_string_view, feature: ne_feature, enabled: bool);
    ne_profile_import_cookies: fn(profile: *mut ne_profile, cookies: *const ne_cookie, count: usize, done: ne_cookie_import_fn, user_data: *mut c_void);
    ne_profile_import_local_storage: fn(profile: *mut ne_profile, origins: *const ne_storage_origin, count: usize, overwrite: bool, done: ne_storage_import_fn, user_data: *mut c_void);
    @optional {
        // October 30, 2026: the ribbon's Audio panel.
        ne_tab_set_audio_muted: fn(tab: *mut ne_tab, muted: bool);
        ne_tab_is_audible: fn(tab: *mut ne_tab) -> bool;
        ne_tab_media_control: fn(tab: *mut ne_tab, control: i32);
    }
}

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

const RTLD_NOW: c_int = 0x2;
const RTLD_LOCAL: c_int = 0x4;

static API: OnceLock<Result<Api, String>> = OnceLock::new();

impl Api {
    /// Loads the framework at `framework` (a `NotolibraEngine.framework`
    /// directory) once per process and checks its API version. Later calls
    /// return the first result, whatever path they pass.
    pub fn load(framework: &Path) -> Result<&'static Api, String> {
        API.get_or_init(|| {
            let binary = framework.join("NotolibraEngine");
            let path = CString::new(binary.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string())?;
            // SAFETY: a NUL-terminated path; the handle is kept for the life of the process.
            let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
            if handle.is_null() {
                // SAFETY: dlerror returns a NUL-terminated message after a failure.
                let error = unsafe { CStr::from_ptr(dlerror()) }.to_string_lossy().into_owned();
                return Err(format!("cannot load {}: {error}", binary.display()));
            }
            // SAFETY: a live handle.
            let api = unsafe { Api::resolve(handle, framework.to_owned())? };
            // SAFETY: resolved from the engine; takes no arguments.
            let version = unsafe { (api.ne_api_version)() };
            if version != NE_API_VERSION {
                return Err(format!("{} has API version {version}; this app needs {NE_API_VERSION}", framework.display()));
            }
            Ok(api)
        })
        .as_ref()
        .map_err(Clone::clone)
    }

    /// The engine loaded by [`Api::load`], if it succeeded.
    pub fn get() -> Option<&'static Api> {
        API.get().and_then(|api| api.as_ref().ok())
    }

    /// The Chromium version the engine was built from.
    pub fn chromium_version(&self) -> String {
        // SAFETY: a static NUL-terminated string from the engine.
        unsafe { CStr::from_ptr((self.ne_chromium_version)()) }.to_string_lossy().into_owned()
    }
}

/// The engine revision the app expects (`native/ENGINE_VERSION`).
pub const ENGINE_VERSION: &str = include_str!("../../../ENGINE_VERSION");

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    /// Compiles a C program printing the header's sizes and offsets, and
    /// compares them with this crate's definitions.
    #[test]
    fn layout_matches_header() {
        let header = concat!(env!("CARGO_MANIFEST_DIR"), "/include");
        let dir = std::env::temp_dir().join(format!("engine-sys-layout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("layout.c");
        let mut program = String::from("#include <stdio.h>\n#include <stddef.h>\n#include \"ne_engine.h\"\nint main(void) {\n");
        let mut expected = Vec::new();
        macro_rules! check {
            ($ty:ident { $($field:ident),* }) => {
                program.push_str(&format!("printf(\"{} %zu\\n\", sizeof({}));\n", stringify!($ty), stringify!($ty)));
                expected.push(format!("{} {}", stringify!($ty), size_of::<$ty>()));
                $(
                    program.push_str(&format!(
                        "printf(\"{}.{} %zu\\n\", offsetof({}, {}));\n",
                        stringify!($ty), stringify!($field), stringify!($ty), stringify!($field)
                    ));
                    expected.push(format!("{}.{} {}", stringify!($ty), stringify!($field), offset_of!($ty, $field)));
                )*
            };
        }
        check!(ne_string_view { data, length });
        check!(ne_rect { x, y, width, height });
        check!(ne_app_config { size, api_version, framework_dir, user_data_dir, locale, keychain_service, argc, argv, pdf_directory });
        check!(ne_tab_config { size, url, background, background_color_argb, surface_color_argb });
        check!(ne_frame { size, frame_id, kind, surface, pixel_width, pixel_height, scale_factor, content_rect, capture_time_us });
        check!(ne_presenter {
            size,
            user_data,
            on_frame,
            on_first_paint,
            on_cursor,
            on_scroll,
            on_background_color,
            on_text_input_state,
            on_ime_cancel,
            on_tooltip
        });
        check!(ne_input_event {
            size,
            kind,
            modifiers,
            x,
            y,
            button,
            click_count,
            delta_x,
            delta_y,
            precise,
            phase,
            native_key_code,
            text,
            momentum_phase,
            unmodified_text,
            flags
        });
        check!(ne_menu_item { command_id, label, enabled, checked, submenu_index, kind, tooltip });
        check!(ne_ui_request {
            size,
            id,
            kind,
            tab,
            origin,
            message,
            detail,
            anchor,
            items,
            item_count,
            selected_index,
            multiple,
            url,
            src_url,
            new_tab,
            disposition,
            file_mode,
            media_type,
            is_editable,
            can_proceed,
            total_bytes,
            download_id,
            mime_type
        });
        check!(ne_ui_delegate {
            size,
            user_data,
            on_request,
            on_cancel,
            on_navigation_state,
            on_find_result,
            on_console_message,
            on_load_event,
            on_download_updated,
            on_favicon,
            on_renderer_gone,
            on_pdf
        });
        check!(ne_pdf_event { size, kind, pdf_id, state, received_bytes, total_bytes, url, path, file_name });
        check!(ne_request_info { size, tab_id, url, initiator, resource_type, method });
        check!(ne_filter_response { size, mime_type, body, body_size });
        check!(ne_ui_response { size, accept, text, secret, command_id, paths, path_count, remember });
        check!(ne_cookie {
            size,
            name,
            value,
            domain,
            path,
            creation_us,
            expiry_us,
            last_access_us,
            last_update_us,
            secure,
            http_only,
            same_site,
            source_scheme,
            partition_site,
            partition_cross_site_ancestor
        });
        check!(ne_cookie_import_result { size, added, updated, unchanged, kept_newer, expired, invalid, refused });
        check!(ne_utf16_view { data, length });
        check!(ne_storage_item { key, value });
        check!(ne_storage_origin { size, origin, items, item_count });
        check!(ne_storage_import_result { size, origins, added, updated, unchanged, kept, refused, invalid_origins });
        program.push_str("return 0;\n}\n");
        std::fs::write(&source, program).unwrap();
        let binary = dir.join("layout");
        let status = std::process::Command::new("cc").args(["-std=c11", "-I", header, "-o"]).arg(&binary).arg(&source).status();
        let Ok(status) = status else {
            eprintln!("no C compiler; layout not checked");
            return;
        };
        assert!(status.success(), "the header doesn't compile");
        let output = std::process::Command::new(&binary).output().unwrap();
        let actual: Vec<String> = String::from_utf8(output.stdout).unwrap().lines().map(str::to_owned).collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(actual, expected);
    }
}
