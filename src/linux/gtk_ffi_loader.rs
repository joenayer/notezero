//! Dynamic `dlopen`/`dlsym` loader for `libgtk-3.so.0` extracted from `gtk_ffi.rs`.

use super::gtk_ffi::GtkLib;
use std::ffi::{c_char, c_int, c_void, CString};

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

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

macro_rules! req_sym {
    ($handle:expr, $sym:ident) => {
        load_sym($handle, concat!(stringify!($sym), "\0").as_bytes())
            .ok_or(concat!("libgtk-3.so.0: missing symbol ", stringify!($sym)))?
    };
}

macro_rules! opt_sym {
    ($handle:expr, $sym:ident) => {
        load_sym($handle, concat!(stringify!($sym), "\0").as_bytes())
    };
}

pub(crate) fn load_gtk_lib() -> Result<GtkLib, String> {
    let lib_name = CString::new("libgtk-3.so.0").map_err(|e| e.to_string())?;
    let handle = unsafe { dlopen(lib_name.as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
    if handle.is_null() {
        return Err("libgtk-3.so.0 not found; install GTK 3 (e.g. libgtk-3-0)".to_owned());
    }
    unsafe {
        Ok(GtkLib {
            gtk_init_check: req_sym!(handle, gtk_init_check),
            gtk_main: req_sym!(handle, gtk_main),
            gtk_main_quit: req_sym!(handle, gtk_main_quit),
            gtk_window_new: req_sym!(handle, gtk_window_new),
            gtk_window_set_title: req_sym!(handle, gtk_window_set_title),
            gtk_window_set_default_size: req_sym!(handle, gtk_window_set_default_size),
            gtk_window_set_titlebar: req_sym!(handle, gtk_window_set_titlebar),
            gtk_window_present: req_sym!(handle, gtk_window_present),
            gtk_window_set_transient_for: req_sym!(handle, gtk_window_set_transient_for),
            gtk_window_set_destroy_with_parent: req_sym!(
                handle,
                gtk_window_set_destroy_with_parent
            ),
            gtk_header_bar_new: req_sym!(handle, gtk_header_bar_new),
            gtk_header_bar_set_title: req_sym!(handle, gtk_header_bar_set_title),
            gtk_header_bar_set_subtitle: req_sym!(handle, gtk_header_bar_set_subtitle),
            gtk_header_bar_set_show_close_button: req_sym!(
                handle,
                gtk_header_bar_set_show_close_button
            ),
            gtk_header_bar_pack_start: req_sym!(handle, gtk_header_bar_pack_start),
            gtk_header_bar_pack_end: req_sym!(handle, gtk_header_bar_pack_end),
            gtk_box_new: req_sym!(handle, gtk_box_new),
            gtk_box_pack_start: req_sym!(handle, gtk_box_pack_start),
            gtk_box_pack_end: req_sym!(handle, gtk_box_pack_end),
            gtk_container_add: req_sym!(handle, gtk_container_add),
            gtk_container_foreach: req_sym!(handle, gtk_container_foreach),
            gtk_widget_show_all: req_sym!(handle, gtk_widget_show_all),
            gtk_widget_set_visible: req_sym!(handle, gtk_widget_set_visible),
            gtk_widget_destroy: req_sym!(handle, gtk_widget_destroy),
            gtk_widget_set_tooltip_text: req_sym!(handle, gtk_widget_set_tooltip_text),
            gtk_widget_get_accessible: opt_sym!(handle, gtk_widget_get_accessible),
            atk_object_set_name: opt_sym!(handle, atk_object_set_name),
            gtk_widget_set_size_request: req_sym!(handle, gtk_widget_set_size_request),
            gtk_widget_grab_focus: req_sym!(handle, gtk_widget_grab_focus),
            gtk_button_new_with_label: req_sym!(handle, gtk_button_new_with_label),
            gtk_button_set_label: req_sym!(handle, gtk_button_set_label),
            gtk_check_button_new_with_label: req_sym!(handle, gtk_check_button_new_with_label),
            gtk_toggle_button_get_active: req_sym!(handle, gtk_toggle_button_get_active),
            gtk_list_box_new: req_sym!(handle, gtk_list_box_new),
            gtk_list_box_insert: req_sym!(handle, gtk_list_box_insert),
            gtk_list_box_get_selected_row: req_sym!(handle, gtk_list_box_get_selected_row),
            gtk_list_box_get_row_at_index: req_sym!(handle, gtk_list_box_get_row_at_index),
            gtk_list_box_select_row: req_sym!(handle, gtk_list_box_select_row),
            gtk_list_box_row_get_index: req_sym!(handle, gtk_list_box_row_get_index),
            gtk_notebook_new: req_sym!(handle, gtk_notebook_new),
            gtk_notebook_append_page: req_sym!(handle, gtk_notebook_append_page),
            gtk_notebook_get_current_page: req_sym!(handle, gtk_notebook_get_current_page),
            gtk_notebook_set_current_page: req_sym!(handle, gtk_notebook_set_current_page),
            gtk_notebook_set_tab_label_text: req_sym!(handle, gtk_notebook_set_tab_label_text),
            gtk_notebook_set_scrollable: req_sym!(handle, gtk_notebook_set_scrollable),
            gtk_notebook_remove_page: req_sym!(handle, gtk_notebook_remove_page),
            gtk_paned_new: req_sym!(handle, gtk_paned_new),
            gtk_paned_pack1: req_sym!(handle, gtk_paned_pack1),
            gtk_paned_pack2: req_sym!(handle, gtk_paned_pack2),
            gtk_paned_set_position: req_sym!(handle, gtk_paned_set_position),
            gtk_scrolled_window_new: req_sym!(handle, gtk_scrolled_window_new),
            gtk_text_view_new: req_sym!(handle, gtk_text_view_new),
            gtk_text_view_get_buffer: req_sym!(handle, gtk_text_view_get_buffer),
            gtk_text_view_set_editable: req_sym!(handle, gtk_text_view_set_editable),
            gtk_text_view_set_wrap_mode: req_sym!(handle, gtk_text_view_set_wrap_mode),
            gtk_text_view_set_monospace: req_sym!(handle, gtk_text_view_set_monospace),
            gtk_text_view_set_left_margin: req_sym!(handle, gtk_text_view_set_left_margin),
            gtk_text_view_set_right_margin: req_sym!(handle, gtk_text_view_set_right_margin),
            gtk_text_view_set_top_margin: req_sym!(handle, gtk_text_view_set_top_margin),
            gtk_text_view_set_bottom_margin: req_sym!(handle, gtk_text_view_set_bottom_margin),
            gtk_text_buffer_set_text: req_sym!(handle, gtk_text_buffer_set_text),
            gtk_text_buffer_insert: req_sym!(handle, gtk_text_buffer_insert),
            gtk_text_buffer_insert_pixbuf: opt_sym!(handle, gtk_text_buffer_insert_pixbuf),
            gtk_text_buffer_delete: req_sym!(handle, gtk_text_buffer_delete),
            gtk_text_buffer_begin_user_action: req_sym!(handle, gtk_text_buffer_begin_user_action),
            gtk_text_buffer_end_user_action: req_sym!(handle, gtk_text_buffer_end_user_action),
            gtk_text_buffer_get_start_iter: req_sym!(handle, gtk_text_buffer_get_start_iter),
            gtk_text_buffer_get_end_iter: req_sym!(handle, gtk_text_buffer_get_end_iter),
            gtk_text_buffer_get_iter_at_offset: req_sym!(
                handle,
                gtk_text_buffer_get_iter_at_offset
            ),
            gtk_text_buffer_get_selection_bounds: req_sym!(
                handle,
                gtk_text_buffer_get_selection_bounds
            ),
            gtk_text_buffer_get_insert: req_sym!(handle, gtk_text_buffer_get_insert),
            gtk_text_buffer_get_iter_at_mark: req_sym!(handle, gtk_text_buffer_get_iter_at_mark),
            gtk_text_iter_get_offset: req_sym!(handle, gtk_text_iter_get_offset),
            gtk_text_buffer_select_range: req_sym!(handle, gtk_text_buffer_select_range),
            gtk_text_buffer_get_char_count: req_sym!(handle, gtk_text_buffer_get_char_count),
            gtk_text_buffer_get_tag_table: req_sym!(handle, gtk_text_buffer_get_tag_table),
            gtk_text_tag_table_lookup: req_sym!(handle, gtk_text_tag_table_lookup),
            gtk_text_buffer_create_tag: req_sym!(handle, gtk_text_buffer_create_tag),
            gtk_text_buffer_apply_tag_by_name: req_sym!(handle, gtk_text_buffer_apply_tag_by_name),
            gtk_text_buffer_remove_tag_by_name: req_sym!(
                handle,
                gtk_text_buffer_remove_tag_by_name
            ),
            gtk_text_view_scroll_to_iter: req_sym!(handle, gtk_text_view_scroll_to_iter),
            gtk_text_buffer_get_text: req_sym!(handle, gtk_text_buffer_get_text),
            gtk_dialog_new: req_sym!(handle, gtk_dialog_new),
            gtk_dialog_get_content_area: req_sym!(handle, gtk_dialog_get_content_area),
            gtk_dialog_add_button: req_sym!(handle, gtk_dialog_add_button),
            gdk_event_get_keyval: req_sym!(handle, gdk_event_get_keyval),
            gdk_event_get_state: req_sym!(handle, gdk_event_get_state),
            gdk_event_get_button: req_sym!(handle, gdk_event_get_button),
            gdk_event_get_coords: req_sym!(handle, gdk_event_get_coords),
            gtk_text_view_window_to_buffer_coords: req_sym!(
                handle,
                gtk_text_view_window_to_buffer_coords
            ),
            gtk_text_view_get_iter_at_location: req_sym!(
                handle,
                gtk_text_view_get_iter_at_location
            ),
            gdk_display_get_default: req_sym!(handle, gdk_display_get_default),
            gtk_clipboard_get_default: req_sym!(handle, gtk_clipboard_get_default),
            gtk_clipboard_set_text: req_sym!(handle, gtk_clipboard_set_text),
            gtk_label_new: req_sym!(handle, gtk_label_new),
            gtk_label_set_text: req_sym!(handle, gtk_label_set_text),
            gtk_label_set_xalign: req_sym!(handle, gtk_label_set_xalign),
            gtk_entry_new: req_sym!(handle, gtk_entry_new),
            gtk_entry_get_text: req_sym!(handle, gtk_entry_get_text),
            gtk_entry_set_text: req_sym!(handle, gtk_entry_set_text),
            gtk_entry_set_placeholder_text: req_sym!(handle, gtk_entry_set_placeholder_text),
            gtk_file_chooser_dialog_new: req_sym!(handle, gtk_file_chooser_dialog_new),
            gtk_dialog_run: req_sym!(handle, gtk_dialog_run),
            gtk_dialog_response: req_sym!(handle, gtk_dialog_response),
            gtk_file_chooser_get_filename: req_sym!(handle, gtk_file_chooser_get_filename),
            gtk_file_chooser_set_current_name: req_sym!(handle, gtk_file_chooser_set_current_name),
            gtk_file_chooser_set_current_folder: req_sym!(
                handle,
                gtk_file_chooser_set_current_folder
            ),
            gtk_file_chooser_set_do_overwrite_confirmation: req_sym!(
                handle,
                gtk_file_chooser_set_do_overwrite_confirmation
            ),
            gtk_file_filter_new: req_sym!(handle, gtk_file_filter_new),
            gtk_file_filter_set_name: req_sym!(handle, gtk_file_filter_set_name),
            gtk_file_filter_add_pattern: req_sym!(handle, gtk_file_filter_add_pattern),
            gtk_file_chooser_add_filter: req_sym!(handle, gtk_file_chooser_add_filter),
            gtk_css_provider_new: req_sym!(handle, gtk_css_provider_new),
            gtk_css_provider_load_from_data: req_sym!(handle, gtk_css_provider_load_from_data),
            gtk_style_context_add_provider_for_screen: req_sym!(
                handle,
                gtk_style_context_add_provider_for_screen
            ),
            gdk_screen_get_default: req_sym!(handle, gdk_screen_get_default),
            g_signal_connect_data: req_sym!(handle, g_signal_connect_data),
            g_free: req_sym!(handle, g_free),
            g_timeout_add: req_sym!(handle, g_timeout_add),
            g_source_remove: req_sym!(handle, g_source_remove),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_152_load_sym_rejects_missing_symbol_and_load_resolves_or_reports_libgtk() {
        let self_handle = unsafe { dlopen(std::ptr::null(), RTLD_LAZY | RTLD_LOCAL) };
        assert!(!self_handle.is_null());
        let missing: Option<unsafe extern "C" fn()> =
            unsafe { load_sym(self_handle, b"notezero_definitely_missing_gtk_sym_r152\0") };
        assert!(missing.is_none());

        let req_missing: Result<unsafe extern "C" fn(), String> =
            (|| -> Result<unsafe extern "C" fn(), String> {
                Ok(unsafe { req_sym!(self_handle, notezero_nonexistent_sym_rule_152) })
            })();
        assert_eq!(
            req_missing.err().as_deref(),
            Some("libgtk-3.so.0: missing symbol notezero_nonexistent_sym_rule_152")
        );

        if let Err(msg) = load_gtk_lib() {
            assert!(
                msg.contains("libgtk-3.so.0"),
                "unexpected GTK loader error: {msg}"
            );
        }
    }
}
