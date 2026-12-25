//! Zero-dependency dynamic FFI loader for GTK 3 (`libgtk-3.so.0`) on Linux (X11 & Wayland).
//!
//! Uses POSIX `dlopen`/`dlsym` so NoteZero compiles with zero extra Rust crates and zero
//! `libgtk-3-dev` build dependencies while delivering a native Linux desktop GUI.

use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CStr, CString};

pub type GPointer = *mut c_void;
pub type GtkWidget = *mut c_void;
pub type GtkTextBuffer = *mut c_void;
pub type GCallback = extern "C" fn();

pub const GTK_WINDOW_TOPLEVEL: c_int = 0;
pub const GTK_ORIENTATION_HORIZONTAL: c_int = 0;
pub const GTK_ORIENTATION_VERTICAL: c_int = 1;
pub const GTK_WRAP_NONE: c_int = 0;
pub const GTK_WRAP_WORD: c_int = 2;
pub const GTK_STYLE_PROVIDER_PRIORITY_APPLICATION: c_uint = 600;
pub const GTK_FILE_CHOOSER_ACTION_OPEN: c_int = 0;
pub const GTK_FILE_CHOOSER_ACTION_SAVE: c_int = 1;
pub const GTK_FILE_CHOOSER_ACTION_SELECT_FOLDER: c_int = 2;
pub const GTK_RESPONSE_ACCEPT: c_int = -3;
#[cfg(test)]
pub const GTK_RESPONSE_DELETE_EVENT: c_int = -4;
pub const GTK_RESPONSE_CANCEL: c_int = -6;
pub const GTK_RESPONSE_YES: c_int = -8;
pub const GTK_RESPONSE_NO: c_int = -9;
pub const GDK_CONTROL_MASK: c_uint = 1 << 2;
pub const GDK_SHIFT_MASK: c_uint = 1 << 0;
pub const GDK_MOD1_MASK: c_uint = 1 << 3;
pub const GTK_TEXT_WINDOW_TEXT: c_int = 2;

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

#[repr(C)]
pub struct GtkTextIter {
    _opaque: [u8; 80],
}

impl GtkTextIter {
    pub fn zeroed() -> Self {
        Self { _opaque: [0u8; 80] }
    }
}

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

unsafe fn load_sym<T>(handle: *mut c_void, name: &[u8]) -> Option<T> {
    let ptr = dlsym(handle, name.as_ptr().cast());
    if ptr.is_null() {
        return None;
    }
    Some(std::mem::transmute_copy(&ptr))
}

pub struct GtkLib {
    pub gtk_init_check: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) -> c_int,
    pub gtk_main: unsafe extern "C" fn(),
    pub gtk_main_quit: unsafe extern "C" fn(),
    pub gtk_window_new: unsafe extern "C" fn(c_int) -> GtkWidget,
    pub gtk_window_set_title: unsafe extern "C" fn(GtkWidget, *const c_char),
    pub gtk_window_set_default_size: unsafe extern "C" fn(GtkWidget, c_int, c_int),
    pub gtk_window_set_titlebar: unsafe extern "C" fn(GtkWidget, GtkWidget),
    pub gtk_window_present: unsafe extern "C" fn(GtkWidget),
    pub gtk_window_set_transient_for: unsafe extern "C" fn(GtkWidget, GtkWidget),
    pub gtk_window_set_destroy_with_parent: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_header_bar_new: unsafe extern "C" fn() -> GtkWidget,
    pub gtk_header_bar_set_title: unsafe extern "C" fn(GtkWidget, *const c_char),
    pub gtk_header_bar_set_subtitle: unsafe extern "C" fn(GtkWidget, *const c_char),
    pub gtk_header_bar_set_show_close_button: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_header_bar_pack_start: unsafe extern "C" fn(GtkWidget, GtkWidget),
    pub gtk_header_bar_pack_end: unsafe extern "C" fn(GtkWidget, GtkWidget),
    pub gtk_box_new: unsafe extern "C" fn(c_int, c_int) -> GtkWidget,
    pub gtk_box_pack_start: unsafe extern "C" fn(GtkWidget, GtkWidget, c_int, c_int, c_uint),
    pub gtk_box_pack_end: unsafe extern "C" fn(GtkWidget, GtkWidget, c_int, c_int, c_uint),
    pub gtk_container_add: unsafe extern "C" fn(GtkWidget, GtkWidget),
    pub gtk_container_foreach:
        unsafe extern "C" fn(GtkWidget, unsafe extern "C" fn(GtkWidget, GPointer), GPointer),
    pub gtk_widget_show_all: unsafe extern "C" fn(GtkWidget),
    pub gtk_widget_set_visible: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_widget_destroy: unsafe extern "C" fn(GtkWidget),
    pub gtk_widget_set_tooltip_text: unsafe extern "C" fn(GtkWidget, *const c_char),
    pub gtk_widget_get_accessible: Option<unsafe extern "C" fn(GtkWidget) -> GPointer>,
    pub atk_object_set_name: Option<unsafe extern "C" fn(GPointer, *const c_char)>,
    pub gtk_widget_set_size_request: unsafe extern "C" fn(GtkWidget, c_int, c_int),
    pub gtk_widget_grab_focus: unsafe extern "C" fn(GtkWidget),
    pub gtk_button_new_with_label: unsafe extern "C" fn(*const c_char) -> GtkWidget,
    pub gtk_button_set_label: unsafe extern "C" fn(GtkWidget, *const c_char),
    pub gtk_check_button_new_with_label: unsafe extern "C" fn(*const c_char) -> GtkWidget,
    pub gtk_toggle_button_get_active: unsafe extern "C" fn(GtkWidget) -> c_int,
    pub gtk_list_box_new: unsafe extern "C" fn() -> GtkWidget,
    pub gtk_list_box_insert: unsafe extern "C" fn(GtkWidget, GtkWidget, c_int),
    pub gtk_list_box_get_selected_row: unsafe extern "C" fn(GtkWidget) -> GtkWidget,
    pub gtk_list_box_get_row_at_index: unsafe extern "C" fn(GtkWidget, c_int) -> GtkWidget,
    pub gtk_list_box_select_row: unsafe extern "C" fn(GtkWidget, GtkWidget),
    pub gtk_list_box_row_get_index: unsafe extern "C" fn(GtkWidget) -> c_int,
    pub gtk_notebook_new: unsafe extern "C" fn() -> GtkWidget,
    pub gtk_notebook_append_page: unsafe extern "C" fn(GtkWidget, GtkWidget, GtkWidget) -> c_int,
    pub gtk_notebook_get_current_page: unsafe extern "C" fn(GtkWidget) -> c_int,
    pub gtk_notebook_set_current_page: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_notebook_set_tab_label_text: unsafe extern "C" fn(GtkWidget, GtkWidget, *const c_char),
    pub gtk_notebook_set_scrollable: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_notebook_remove_page: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_paned_new: unsafe extern "C" fn(c_int) -> GtkWidget,
    pub gtk_paned_pack1: unsafe extern "C" fn(GtkWidget, GtkWidget, c_int, c_int),
    pub gtk_paned_pack2: unsafe extern "C" fn(GtkWidget, GtkWidget, c_int, c_int),
    pub gtk_paned_set_position: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_scrolled_window_new: unsafe extern "C" fn(GPointer, GPointer) -> GtkWidget,
    pub gtk_text_view_new: unsafe extern "C" fn() -> GtkWidget,
    pub gtk_text_view_get_buffer: unsafe extern "C" fn(GtkWidget) -> GtkTextBuffer,
    pub gtk_text_view_set_editable: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_text_view_set_wrap_mode: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_text_view_set_monospace: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_text_view_set_left_margin: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_text_view_set_right_margin: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_text_view_set_top_margin: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_text_view_set_bottom_margin: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_text_buffer_set_text: unsafe extern "C" fn(GtkTextBuffer, *const c_char, c_int),
    pub gtk_text_buffer_insert:
        unsafe extern "C" fn(GtkTextBuffer, *mut GtkTextIter, *const c_char, c_int),
    pub gtk_text_buffer_insert_pixbuf:
        Option<unsafe extern "C" fn(GtkTextBuffer, *mut GtkTextIter, GPointer)>,
    pub gtk_text_buffer_delete:
        unsafe extern "C" fn(GtkTextBuffer, *mut GtkTextIter, *mut GtkTextIter),
    pub gtk_text_buffer_begin_user_action: unsafe extern "C" fn(GtkTextBuffer),
    pub gtk_text_buffer_end_user_action: unsafe extern "C" fn(GtkTextBuffer),
    pub gtk_text_buffer_get_start_iter: unsafe extern "C" fn(GtkTextBuffer, *mut GtkTextIter),
    pub gtk_text_buffer_get_end_iter: unsafe extern "C" fn(GtkTextBuffer, *mut GtkTextIter),
    pub gtk_text_buffer_get_iter_at_offset:
        unsafe extern "C" fn(GtkTextBuffer, *mut GtkTextIter, c_int),
    pub gtk_text_buffer_get_selection_bounds:
        unsafe extern "C" fn(GtkTextBuffer, *mut GtkTextIter, *mut GtkTextIter) -> c_int,
    pub gtk_text_buffer_get_insert: unsafe extern "C" fn(GtkTextBuffer) -> GPointer,
    pub gtk_text_buffer_get_iter_at_mark:
        unsafe extern "C" fn(GtkTextBuffer, *mut GtkTextIter, GPointer),
    pub gtk_text_iter_get_offset: unsafe extern "C" fn(*const GtkTextIter) -> c_int,
    pub gtk_text_buffer_select_range:
        unsafe extern "C" fn(GtkTextBuffer, *const GtkTextIter, *const GtkTextIter),
    pub gtk_text_buffer_get_char_count: unsafe extern "C" fn(GtkTextBuffer) -> c_int,
    pub gtk_text_buffer_get_tag_table: unsafe extern "C" fn(GtkTextBuffer) -> GPointer,
    pub gtk_text_tag_table_lookup: unsafe extern "C" fn(GPointer, *const c_char) -> GPointer,
    pub gtk_text_buffer_create_tag:
        unsafe extern "C" fn(GtkTextBuffer, *const c_char, ...) -> GPointer,
    pub gtk_text_buffer_apply_tag_by_name:
        unsafe extern "C" fn(GtkTextBuffer, *const c_char, *const GtkTextIter, *const GtkTextIter),
    pub gtk_text_buffer_remove_tag_by_name:
        unsafe extern "C" fn(GtkTextBuffer, *const c_char, *const GtkTextIter, *const GtkTextIter),
    pub gtk_text_view_scroll_to_iter:
        unsafe extern "C" fn(GtkWidget, *mut GtkTextIter, f64, c_int, f64, f64) -> c_int,
    pub gtk_text_buffer_get_text: unsafe extern "C" fn(
        GtkTextBuffer,
        *const GtkTextIter,
        *const GtkTextIter,
        c_int,
    ) -> *mut c_char,
    pub gtk_dialog_new: unsafe extern "C" fn() -> GtkWidget,
    pub gtk_dialog_get_content_area: unsafe extern "C" fn(GtkWidget) -> GtkWidget,
    pub gtk_dialog_add_button: unsafe extern "C" fn(GtkWidget, *const c_char, c_int) -> GtkWidget,
    pub gdk_event_get_keyval: unsafe extern "C" fn(GPointer, *mut c_uint) -> c_int,
    pub gdk_event_get_state: unsafe extern "C" fn(GPointer, *mut c_uint) -> c_int,
    pub gdk_event_get_button: unsafe extern "C" fn(GPointer, *mut c_uint) -> c_int,
    pub gdk_event_get_coords: unsafe extern "C" fn(GPointer, *mut f64, *mut f64) -> c_int,
    pub gtk_text_view_window_to_buffer_coords:
        unsafe extern "C" fn(GtkWidget, c_int, c_int, c_int, *mut c_int, *mut c_int),
    pub gtk_text_view_get_iter_at_location:
        unsafe extern "C" fn(GtkWidget, *mut GtkTextIter, c_int, c_int),
    pub gdk_display_get_default: unsafe extern "C" fn() -> GPointer,
    pub gtk_clipboard_get_default: unsafe extern "C" fn(GPointer) -> GPointer,
    pub gtk_clipboard_set_text: unsafe extern "C" fn(GPointer, *const c_char, c_int),
    pub gtk_label_new: unsafe extern "C" fn(*const c_char) -> GtkWidget,
    pub gtk_label_set_text: unsafe extern "C" fn(GtkWidget, *const c_char),
    pub gtk_label_set_xalign: unsafe extern "C" fn(GtkWidget, f32),
    pub gtk_entry_new: unsafe extern "C" fn() -> GtkWidget,
    pub gtk_entry_get_text: unsafe extern "C" fn(GtkWidget) -> *const c_char,
    pub gtk_entry_set_text: unsafe extern "C" fn(GtkWidget, *const c_char),
    pub gtk_entry_set_placeholder_text: unsafe extern "C" fn(GtkWidget, *const c_char),
    pub gtk_file_chooser_dialog_new: unsafe extern "C" fn(
        *const c_char,
        GtkWidget,
        c_int,
        *const c_char,
        c_int,
        *const c_char,
        c_int,
        *const c_char,
    ) -> GtkWidget,
    pub gtk_dialog_run: unsafe extern "C" fn(GtkWidget) -> c_int,
    pub gtk_dialog_response: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_file_chooser_get_filename: unsafe extern "C" fn(GtkWidget) -> *mut c_char,
    pub gtk_file_chooser_set_current_name: unsafe extern "C" fn(GtkWidget, *const c_char),
    pub gtk_file_chooser_set_current_folder:
        unsafe extern "C" fn(GtkWidget, *const c_char) -> c_int,
    pub gtk_file_chooser_set_do_overwrite_confirmation: unsafe extern "C" fn(GtkWidget, c_int),
    pub gtk_file_filter_new: unsafe extern "C" fn() -> GPointer,
    pub gtk_file_filter_set_name: unsafe extern "C" fn(GPointer, *const c_char),
    pub gtk_file_filter_add_pattern: unsafe extern "C" fn(GPointer, *const c_char),
    pub gtk_file_chooser_add_filter: unsafe extern "C" fn(GtkWidget, GPointer),
    pub gtk_css_provider_new: unsafe extern "C" fn() -> GPointer,
    pub gtk_css_provider_load_from_data:
        unsafe extern "C" fn(GPointer, *const c_char, isize, *mut GPointer) -> c_int,
    pub gtk_style_context_add_provider_for_screen: unsafe extern "C" fn(GPointer, GPointer, c_uint),
    pub gdk_screen_get_default: unsafe extern "C" fn() -> GPointer,
    pub g_signal_connect_data: unsafe extern "C" fn(
        GPointer,
        *const c_char,
        GCallback,
        GPointer,
        GPointer,
        c_int,
    ) -> c_ulong,
    pub g_free: unsafe extern "C" fn(GPointer),
    pub g_timeout_add:
        unsafe extern "C" fn(c_uint, unsafe extern "C" fn(GPointer) -> c_int, GPointer) -> c_uint,
    pub g_source_remove: unsafe extern "C" fn(c_uint) -> c_int,
}

impl GtkLib {
    pub fn load() -> Result<Self, String> {
        let lib_name = CString::new("libgtk-3.so.0").map_err(|e| e.to_string())?;
        let handle = unsafe { dlopen(lib_name.as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if handle.is_null() {
            return Err("libgtk-3.so.0 not found; install GTK 3 (e.g. libgtk-3-0)".to_owned());
        }
        unsafe {
            Ok(Self {
                gtk_init_check: load_sym(handle, b"gtk_init_check\0").ok_or("gtk_init_check")?,
                gtk_main: load_sym(handle, b"gtk_main\0").ok_or("gtk_main")?,
                gtk_main_quit: load_sym(handle, b"gtk_main_quit\0").ok_or("gtk_main_quit")?,
                gtk_window_new: load_sym(handle, b"gtk_window_new\0").ok_or("gtk_window_new")?,
                gtk_window_set_title: load_sym(handle, b"gtk_window_set_title\0")
                    .ok_or("gtk_window_set_title")?,
                gtk_window_set_default_size: load_sym(handle, b"gtk_window_set_default_size\0")
                    .ok_or("gtk_window_set_default_size")?,
                gtk_window_set_titlebar: load_sym(handle, b"gtk_window_set_titlebar\0")
                    .ok_or("gtk_window_set_titlebar")?,
                gtk_window_present: load_sym(handle, b"gtk_window_present\0")
                    .ok_or("gtk_window_present")?,
                gtk_window_set_transient_for: load_sym(handle, b"gtk_window_set_transient_for\0")
                    .ok_or("gtk_window_set_transient_for")?,
                gtk_window_set_destroy_with_parent: load_sym(
                    handle,
                    b"gtk_window_set_destroy_with_parent\0",
                )
                .ok_or("gtk_window_set_destroy_with_parent")?,
                gtk_header_bar_new: load_sym(handle, b"gtk_header_bar_new\0")
                    .ok_or("gtk_header_bar_new")?,
                gtk_header_bar_set_title: load_sym(handle, b"gtk_header_bar_set_title\0")
                    .ok_or("gtk_header_bar_set_title")?,
                gtk_header_bar_set_subtitle: load_sym(handle, b"gtk_header_bar_set_subtitle\0")
                    .ok_or("gtk_header_bar_set_subtitle")?,
                gtk_header_bar_set_show_close_button: load_sym(
                    handle,
                    b"gtk_header_bar_set_show_close_button\0",
                )
                .ok_or("gtk_header_bar_set_show_close_button")?,
                gtk_header_bar_pack_start: load_sym(handle, b"gtk_header_bar_pack_start\0")
                    .ok_or("gtk_header_bar_pack_start")?,
                gtk_header_bar_pack_end: load_sym(handle, b"gtk_header_bar_pack_end\0")
                    .ok_or("gtk_header_bar_pack_end")?,
                gtk_box_new: load_sym(handle, b"gtk_box_new\0").ok_or("gtk_box_new")?,
                gtk_box_pack_start: load_sym(handle, b"gtk_box_pack_start\0")
                    .ok_or("gtk_box_pack_start")?,
                gtk_box_pack_end: load_sym(handle, b"gtk_box_pack_end\0")
                    .ok_or("gtk_box_pack_end")?,
                gtk_container_add: load_sym(handle, b"gtk_container_add\0")
                    .ok_or("gtk_container_add")?,
                gtk_container_foreach: load_sym(handle, b"gtk_container_foreach\0")
                    .ok_or("gtk_container_foreach")?,
                gtk_widget_show_all: load_sym(handle, b"gtk_widget_show_all\0")
                    .ok_or("gtk_widget_show_all")?,
                gtk_widget_set_visible: load_sym(handle, b"gtk_widget_set_visible\0")
                    .ok_or("gtk_widget_set_visible")?,
                gtk_widget_destroy: load_sym(handle, b"gtk_widget_destroy\0")
                    .ok_or("gtk_widget_destroy")?,
                gtk_widget_set_tooltip_text: load_sym(handle, b"gtk_widget_set_tooltip_text\0")
                    .ok_or("gtk_widget_set_tooltip_text")?,
                gtk_widget_get_accessible: load_sym(handle, b"gtk_widget_get_accessible\0"),
                atk_object_set_name: load_sym(handle, b"atk_object_set_name\0"),
                gtk_widget_set_size_request: load_sym(handle, b"gtk_widget_set_size_request\0")
                    .ok_or("gtk_widget_set_size_request")?,
                gtk_widget_grab_focus: load_sym(handle, b"gtk_widget_grab_focus\0")
                    .ok_or("gtk_widget_grab_focus")?,
                gtk_button_new_with_label: load_sym(handle, b"gtk_button_new_with_label\0")
                    .ok_or("gtk_button_new_with_label")?,
                gtk_button_set_label: load_sym(handle, b"gtk_button_set_label\0")
                    .ok_or("gtk_button_set_label")?,
                gtk_check_button_new_with_label: load_sym(
                    handle,
                    b"gtk_check_button_new_with_label\0",
                )
                .ok_or("gtk_check_button_new_with_label")?,
                gtk_toggle_button_get_active: load_sym(handle, b"gtk_toggle_button_get_active\0")
                    .ok_or("gtk_toggle_button_get_active")?,
                gtk_list_box_new: load_sym(handle, b"gtk_list_box_new\0")
                    .ok_or("gtk_list_box_new")?,
                gtk_list_box_insert: load_sym(handle, b"gtk_list_box_insert\0")
                    .ok_or("gtk_list_box_insert")?,
                gtk_list_box_get_selected_row: load_sym(handle, b"gtk_list_box_get_selected_row\0")
                    .ok_or("gtk_list_box_get_selected_row")?,
                gtk_list_box_get_row_at_index: load_sym(handle, b"gtk_list_box_get_row_at_index\0")
                    .ok_or("gtk_list_box_get_row_at_index")?,
                gtk_list_box_select_row: load_sym(handle, b"gtk_list_box_select_row\0")
                    .ok_or("gtk_list_box_select_row")?,
                gtk_list_box_row_get_index: load_sym(handle, b"gtk_list_box_row_get_index\0")
                    .ok_or("gtk_list_box_row_get_index")?,
                gtk_notebook_new: load_sym(handle, b"gtk_notebook_new\0")
                    .ok_or("gtk_notebook_new")?,
                gtk_notebook_append_page: load_sym(handle, b"gtk_notebook_append_page\0")
                    .ok_or("gtk_notebook_append_page")?,
                gtk_notebook_get_current_page: load_sym(handle, b"gtk_notebook_get_current_page\0")
                    .ok_or("gtk_notebook_get_current_page")?,
                gtk_notebook_set_current_page: load_sym(handle, b"gtk_notebook_set_current_page\0")
                    .ok_or("gtk_notebook_set_current_page")?,
                gtk_notebook_set_tab_label_text: load_sym(
                    handle,
                    b"gtk_notebook_set_tab_label_text\0",
                )
                .ok_or("gtk_notebook_set_tab_label_text")?,
                gtk_notebook_set_scrollable: load_sym(handle, b"gtk_notebook_set_scrollable\0")
                    .ok_or("gtk_notebook_set_scrollable")?,
                gtk_notebook_remove_page: load_sym(handle, b"gtk_notebook_remove_page\0")
                    .ok_or("gtk_notebook_remove_page")?,
                gtk_paned_new: load_sym(handle, b"gtk_paned_new\0").ok_or("gtk_paned_new")?,
                gtk_paned_pack1: load_sym(handle, b"gtk_paned_pack1\0").ok_or("gtk_paned_pack1")?,
                gtk_paned_pack2: load_sym(handle, b"gtk_paned_pack2\0").ok_or("gtk_paned_pack2")?,
                gtk_paned_set_position: load_sym(handle, b"gtk_paned_set_position\0")
                    .ok_or("gtk_paned_set_position")?,
                gtk_scrolled_window_new: load_sym(handle, b"gtk_scrolled_window_new\0")
                    .ok_or("gtk_scrolled_window_new")?,
                gtk_text_view_new: load_sym(handle, b"gtk_text_view_new\0")
                    .ok_or("gtk_text_view_new")?,
                gtk_text_view_get_buffer: load_sym(handle, b"gtk_text_view_get_buffer\0")
                    .ok_or("gtk_text_view_get_buffer")?,
                gtk_text_view_set_editable: load_sym(handle, b"gtk_text_view_set_editable\0")
                    .ok_or("gtk_text_view_set_editable")?,
                gtk_text_view_set_wrap_mode: load_sym(handle, b"gtk_text_view_set_wrap_mode\0")
                    .ok_or("gtk_text_view_set_wrap_mode")?,
                gtk_text_view_set_monospace: load_sym(handle, b"gtk_text_view_set_monospace\0")
                    .ok_or("gtk_text_view_set_monospace")?,
                gtk_text_view_set_left_margin: load_sym(handle, b"gtk_text_view_set_left_margin\0")
                    .ok_or("gtk_text_view_set_left_margin")?,
                gtk_text_view_set_right_margin: load_sym(
                    handle,
                    b"gtk_text_view_set_right_margin\0",
                )
                .ok_or("gtk_text_view_set_right_margin")?,
                gtk_text_view_set_top_margin: load_sym(handle, b"gtk_text_view_set_top_margin\0")
                    .ok_or("gtk_text_view_set_top_margin")?,
                gtk_text_view_set_bottom_margin: load_sym(
                    handle,
                    b"gtk_text_view_set_bottom_margin\0",
                )
                .ok_or("gtk_text_view_set_bottom_margin")?,
                gtk_text_buffer_set_text: load_sym(handle, b"gtk_text_buffer_set_text\0")
                    .ok_or("gtk_text_buffer_set_text")?,
                gtk_text_buffer_insert: load_sym(handle, b"gtk_text_buffer_insert\0")
                    .ok_or("gtk_text_buffer_insert")?,
                gtk_text_buffer_insert_pixbuf: load_sym(handle, b"gtk_text_buffer_insert_pixbuf\0"),
                gtk_text_buffer_delete: load_sym(handle, b"gtk_text_buffer_delete\0")
                    .ok_or("gtk_text_buffer_delete")?,
                gtk_text_buffer_begin_user_action: load_sym(
                    handle,
                    b"gtk_text_buffer_begin_user_action\0",
                )
                .ok_or("gtk_text_buffer_begin_user_action")?,
                gtk_text_buffer_end_user_action: load_sym(
                    handle,
                    b"gtk_text_buffer_end_user_action\0",
                )
                .ok_or("gtk_text_buffer_end_user_action")?,
                gtk_text_buffer_get_start_iter: load_sym(
                    handle,
                    b"gtk_text_buffer_get_start_iter\0",
                )
                .ok_or("gtk_text_buffer_get_start_iter")?,
                gtk_text_buffer_get_end_iter: load_sym(handle, b"gtk_text_buffer_get_end_iter\0")
                    .ok_or("gtk_text_buffer_get_end_iter")?,
                gtk_text_buffer_get_iter_at_offset: load_sym(
                    handle,
                    b"gtk_text_buffer_get_iter_at_offset\0",
                )
                .ok_or("gtk_text_buffer_get_iter_at_offset")?,
                gtk_text_buffer_get_selection_bounds: load_sym(
                    handle,
                    b"gtk_text_buffer_get_selection_bounds\0",
                )
                .ok_or("gtk_text_buffer_get_selection_bounds")?,
                gtk_text_buffer_get_insert: load_sym(handle, b"gtk_text_buffer_get_insert\0")
                    .ok_or("gtk_text_buffer_get_insert")?,
                gtk_text_buffer_get_iter_at_mark: load_sym(
                    handle,
                    b"gtk_text_buffer_get_iter_at_mark\0",
                )
                .ok_or("gtk_text_buffer_get_iter_at_mark")?,
                gtk_text_iter_get_offset: load_sym(handle, b"gtk_text_iter_get_offset\0")
                    .ok_or("gtk_text_iter_get_offset")?,
                gtk_text_buffer_select_range: load_sym(handle, b"gtk_text_buffer_select_range\0")
                    .ok_or("gtk_text_buffer_select_range")?,
                gtk_text_buffer_get_char_count: load_sym(
                    handle,
                    b"gtk_text_buffer_get_char_count\0",
                )
                .ok_or("gtk_text_buffer_get_char_count")?,
                gtk_text_buffer_get_tag_table: load_sym(handle, b"gtk_text_buffer_get_tag_table\0")
                    .ok_or("gtk_text_buffer_get_tag_table")?,
                gtk_text_tag_table_lookup: load_sym(handle, b"gtk_text_tag_table_lookup\0")
                    .ok_or("gtk_text_tag_table_lookup")?,
                gtk_text_buffer_create_tag: load_sym(handle, b"gtk_text_buffer_create_tag\0")
                    .ok_or("gtk_text_buffer_create_tag")?,
                gtk_text_buffer_apply_tag_by_name: load_sym(
                    handle,
                    b"gtk_text_buffer_apply_tag_by_name\0",
                )
                .ok_or("gtk_text_buffer_apply_tag_by_name")?,
                gtk_text_buffer_remove_tag_by_name: load_sym(
                    handle,
                    b"gtk_text_buffer_remove_tag_by_name\0",
                )
                .ok_or("gtk_text_buffer_remove_tag_by_name")?,
                gtk_text_view_scroll_to_iter: load_sym(handle, b"gtk_text_view_scroll_to_iter\0")
                    .ok_or("gtk_text_view_scroll_to_iter")?,
                gtk_text_buffer_get_text: load_sym(handle, b"gtk_text_buffer_get_text\0")
                    .ok_or("gtk_text_buffer_get_text")?,
                gtk_dialog_new: load_sym(handle, b"gtk_dialog_new\0").ok_or("gtk_dialog_new")?,
                gtk_dialog_get_content_area: load_sym(handle, b"gtk_dialog_get_content_area\0")
                    .ok_or("gtk_dialog_get_content_area")?,
                gtk_dialog_add_button: load_sym(handle, b"gtk_dialog_add_button\0")
                    .ok_or("gtk_dialog_add_button")?,
                gdk_event_get_keyval: load_sym(handle, b"gdk_event_get_keyval\0")
                    .ok_or("gdk_event_get_keyval")?,
                gdk_event_get_state: load_sym(handle, b"gdk_event_get_state\0")
                    .ok_or("gdk_event_get_state")?,
                gdk_event_get_button: load_sym(handle, b"gdk_event_get_button\0")
                    .ok_or("gdk_event_get_button")?,
                gdk_event_get_coords: load_sym(handle, b"gdk_event_get_coords\0")
                    .ok_or("gdk_event_get_coords")?,
                gtk_text_view_window_to_buffer_coords: load_sym(
                    handle,
                    b"gtk_text_view_window_to_buffer_coords\0",
                )
                .ok_or("gtk_text_view_window_to_buffer_coords")?,
                gtk_text_view_get_iter_at_location: load_sym(
                    handle,
                    b"gtk_text_view_get_iter_at_location\0",
                )
                .ok_or("gtk_text_view_get_iter_at_location")?,
                gdk_display_get_default: load_sym(handle, b"gdk_display_get_default\0")
                    .ok_or("gdk_display_get_default")?,
                gtk_clipboard_get_default: load_sym(handle, b"gtk_clipboard_get_default\0")
                    .ok_or("gtk_clipboard_get_default")?,
                gtk_clipboard_set_text: load_sym(handle, b"gtk_clipboard_set_text\0")
                    .ok_or("gtk_clipboard_set_text")?,
                gtk_label_new: load_sym(handle, b"gtk_label_new\0").ok_or("gtk_label_new")?,
                gtk_label_set_text: load_sym(handle, b"gtk_label_set_text\0")
                    .ok_or("gtk_label_set_text")?,
                gtk_label_set_xalign: load_sym(handle, b"gtk_label_set_xalign\0")
                    .ok_or("gtk_label_set_xalign")?,
                gtk_entry_new: load_sym(handle, b"gtk_entry_new\0").ok_or("gtk_entry_new")?,
                gtk_entry_get_text: load_sym(handle, b"gtk_entry_get_text\0")
                    .ok_or("gtk_entry_get_text")?,
                gtk_entry_set_text: load_sym(handle, b"gtk_entry_set_text\0")
                    .ok_or("gtk_entry_set_text")?,
                gtk_entry_set_placeholder_text: load_sym(
                    handle,
                    b"gtk_entry_set_placeholder_text\0",
                )
                .ok_or("gtk_entry_set_placeholder_text")?,
                gtk_file_chooser_dialog_new: load_sym(handle, b"gtk_file_chooser_dialog_new\0")
                    .ok_or("gtk_file_chooser_dialog_new")?,
                gtk_dialog_run: load_sym(handle, b"gtk_dialog_run\0").ok_or("gtk_dialog_run")?,
                gtk_dialog_response: load_sym(handle, b"gtk_dialog_response\0")
                    .ok_or("gtk_dialog_response")?,
                gtk_file_chooser_get_filename: load_sym(handle, b"gtk_file_chooser_get_filename\0")
                    .ok_or("gtk_file_chooser_get_filename")?,
                gtk_file_chooser_set_current_name: load_sym(
                    handle,
                    b"gtk_file_chooser_set_current_name\0",
                )
                .ok_or("gtk_file_chooser_set_current_name")?,
                gtk_file_chooser_set_current_folder: load_sym(
                    handle,
                    b"gtk_file_chooser_set_current_folder\0",
                )
                .ok_or("gtk_file_chooser_set_current_folder")?,
                gtk_file_chooser_set_do_overwrite_confirmation: load_sym(
                    handle,
                    b"gtk_file_chooser_set_do_overwrite_confirmation\0",
                )
                .ok_or("gtk_file_chooser_set_do_overwrite_confirmation")?,
                gtk_file_filter_new: load_sym(handle, b"gtk_file_filter_new\0")
                    .ok_or("gtk_file_filter_new")?,
                gtk_file_filter_set_name: load_sym(handle, b"gtk_file_filter_set_name\0")
                    .ok_or("gtk_file_filter_set_name")?,
                gtk_file_filter_add_pattern: load_sym(handle, b"gtk_file_filter_add_pattern\0")
                    .ok_or("gtk_file_filter_add_pattern")?,
                gtk_file_chooser_add_filter: load_sym(handle, b"gtk_file_chooser_add_filter\0")
                    .ok_or("gtk_file_chooser_add_filter")?,
                gtk_css_provider_new: load_sym(handle, b"gtk_css_provider_new\0")
                    .ok_or("gtk_css_provider_new")?,
                gtk_css_provider_load_from_data: load_sym(
                    handle,
                    b"gtk_css_provider_load_from_data\0",
                )
                .ok_or("gtk_css_provider_load_from_data")?,
                gtk_style_context_add_provider_for_screen: load_sym(
                    handle,
                    b"gtk_style_context_add_provider_for_screen\0",
                )
                .ok_or("gtk_style_context_add_provider_for_screen")?,
                gdk_screen_get_default: load_sym(handle, b"gdk_screen_get_default\0")
                    .ok_or("gdk_screen_get_default")?,
                g_signal_connect_data: load_sym(handle, b"g_signal_connect_data\0")
                    .ok_or("g_signal_connect_data")?,
                g_free: load_sym(handle, b"g_free\0").ok_or("g_free")?,
                g_timeout_add: load_sym(handle, b"g_timeout_add\0").ok_or("g_timeout_add")?,
                g_source_remove: load_sym(handle, b"g_source_remove\0").ok_or("g_source_remove")?,
            })
        }
    }

    pub unsafe fn connect(&self, instance: GPointer, signal: &str, cb: GCallback, data: GPointer) {
        if let Ok(sig) = CString::new(signal) {
            (self.g_signal_connect_data)(instance, sig.as_ptr(), cb, data, std::ptr::null_mut(), 0);
        }
    }

    pub unsafe fn read_buffer(&self, buf: GtkTextBuffer) -> String {
        let mut start = GtkTextIter::zeroed();
        let mut end = GtkTextIter::zeroed();
        (self.gtk_text_buffer_get_start_iter)(buf, &mut start);
        (self.gtk_text_buffer_get_end_iter)(buf, &mut end);
        let raw = (self.gtk_text_buffer_get_text)(buf, &start, &end, 1);
        if raw.is_null() {
            return String::new();
        }
        let s = CStr::from_ptr(raw).to_string_lossy().into_owned();
        (self.g_free)(raw.cast());
        s
    }

    pub unsafe fn write_buffer(&self, buf: GtkTextBuffer, text: &str) {
        let (clean, _) = sanitize_for_gtk_utf8(text);
        (self.gtk_text_buffer_set_text)(buf, clean.as_ptr().cast(), clean.len() as c_int);
    }

    /// Sets the AT-SPI / ATK programmatic accessible name on a GTK 3 widget (WCAG 4.1.2).
    pub unsafe fn set_accessible_name(&self, widget: GtkWidget, name: &str) {
        if let (Some(get_acc), Some(set_name)) =
            (self.gtk_widget_get_accessible, self.atk_object_set_name)
        {
            let acc = get_acc(widget);
            if !acc.is_null() {
                set_name(acc, cstr(name).as_ptr());
            }
        }
    }
}

pub fn cstr(s: &str) -> CString {
    CString::new(s).unwrap_or_else(|_| CString::new("").unwrap_or_default())
}

/// Replaces embedded NUL (`\0`) bytes with `U+FFFD` so GLib's `g_utf8_validate`
/// inside `gtk_text_buffer_set_text` / `gtk_text_buffer_insert` never rejects valid Rust `&str`.
pub fn sanitize_for_gtk_utf8(text: &str) -> (std::borrow::Cow<'_, str>, usize) {
    let nul_count = text.as_bytes().iter().filter(|&&b| b == 0).count();
    if nul_count == 0 {
        (std::borrow::Cow::Borrowed(text), 0)
    } else {
        (
            std::borrow::Cow::Owned(text.replace('\0', "\u{FFFD}")),
            nul_count,
        )
    }
}

static SUPPRESS_CHANGE_DEPTH: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
/// RAII guard suppressing GTK `changed`/`mark-set` callbacks across FFI (LLVM DSE & aliasing safe).
pub(crate) struct SuppressChangeGuard(std::marker::PhantomData<*const ()>);
impl SuppressChangeGuard {
    pub(crate) fn enter() -> Self {
        SUPPRESS_CHANGE_DEPTH.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self(std::marker::PhantomData)
    }
}
impl Drop for SuppressChangeGuard {
    fn drop(&mut self) {
        SUPPRESS_CHANGE_DEPTH.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}
pub(crate) fn is_change_suppressed() -> bool {
    SUPPRESS_CHANGE_DEPTH.load(std::sync::atomic::Ordering::SeqCst) > 0
}
