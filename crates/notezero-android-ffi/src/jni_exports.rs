//! Thin panic-guarded JNI entrypoints delegating to pure-Rust `crate::bridge`.

use std::panic::{catch_unwind, AssertUnwindSafe};

use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jbyteArray, jstring, JNI_TRUE};
use jni::JNIEnv;

use crate::bridge;

fn to_jstring(env: &mut JNIEnv, value: &str) -> jstring {
    match env.new_string(value) {
        Ok(s) => s.into_raw(),
        Err(_) => {
            let _ = env.exception_clear();
            std::ptr::null_mut()
        }
    }
}

fn read_opt_jstring(env: &mut JNIEnv, input: JString) -> Option<String> {
    if input.is_null() {
        return None;
    }
    match env.get_string(&input) {
        Ok(s) => Some(s.into()),
        Err(_) => {
            let _ = env.exception_clear();
            None
        }
    }
}

fn read_bounded_byte_array(env: &mut JNIEnv, bytes: JByteArray) -> Result<Vec<u8>, String> {
    if bytes.is_null() {
        return Err("input byte array is null".to_string());
    }
    let len = match env.get_array_length(&bytes) {
        Ok(n) if n >= 0 => n as usize,
        _ => {
            let _ = env.exception_clear();
            return Err("failed to inspect input byte array length".to_string());
        }
    };
    if len > bridge::MAX_INPUT_BYTES {
        return Err(format!(
            "File exceeds 16 MiB instant-render ceiling ({len} bytes); open in streaming source mode"
        ));
    }
    env.convert_byte_array(bytes).map_err(|_| {
        let _ = env.exception_clear();
        "failed to read input byte array".to_string()
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_notezero_android_NoteZeroBridge_openAndRenderJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    bytes: JByteArray<'local>,
    filename: JString<'local>,
    theme: JString<'local>,
    mask_secrets: jboolean,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let raw_bytes = match read_bounded_byte_array(&mut env, bytes) {
            Ok(b) => b,
            Err(msg) => return bridge::open_and_render_error_json(&msg),
        };
        let fname = read_opt_jstring(&mut env, filename);
        let theme_str = read_opt_jstring(&mut env, theme).unwrap_or_else(|| "light".to_string());
        bridge::open_and_render_json(
            &raw_bytes,
            fname.as_deref(),
            &theme_str,
            mask_secrets == JNI_TRUE,
        )
    }));
    let payload =
        result.unwrap_or_else(|_| r#"{"ok":false,"error":"internal bridge error"}"#.to_string());
    to_jstring(&mut env, &payload)
}

#[no_mangle]
pub extern "system" fn Java_dev_notezero_android_NoteZeroBridge_exportPdfBytes<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    bytes: JByteArray<'local>,
    filename: JString<'local>,
    mask_secrets: jboolean,
) -> jbyteArray {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let raw_bytes = read_bounded_byte_array(&mut env, bytes).ok()?;
        let fname = read_opt_jstring(&mut env, filename);
        bridge::export_pdf_bytes(&raw_bytes, fname.as_deref(), mask_secrets == JNI_TRUE).ok()
    }));
    match result {
        Ok(Some(pdf)) => match env.byte_array_from_slice(&pdf) {
            Ok(arr) => arr.into_raw(),
            Err(_) => {
                let _ = env.exception_clear();
                std::ptr::null_mut()
            }
        },
        _ => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_dev_notezero_android_NoteZeroBridge_cleanAiOutputJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    input: JString<'local>,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let text = read_opt_jstring(&mut env, input).unwrap_or_default();
        bridge::clean_ai_output_json(&text)
    }));
    let payload =
        result.unwrap_or_else(|_| r#"{"ok":false,"error":"internal bridge error"}"#.to_string());
    to_jstring(&mut env, &payload)
}

#[no_mangle]
pub extern "system" fn Java_dev_notezero_android_NoteZeroBridge_formatJsonPrettyJson<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    input: JString<'local>,
) -> jstring {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let text = read_opt_jstring(&mut env, input).unwrap_or_default();
        bridge::format_json_pretty_json(&text)
    }));
    let payload =
        result.unwrap_or_else(|_| r#"{"ok":false,"error":"internal bridge error"}"#.to_string());
    to_jstring(&mut env, &payload)
}
