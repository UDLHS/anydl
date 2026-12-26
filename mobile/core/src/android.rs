//! What Kotlin sees: `Engine.start` once, then `Engine.call`.

use crate::Core;
use jni::{
    errors::ThrowRuntimeExAndDefault,
    objects::{JClass, JObject, JString},
    EnvUnowned,
};
use std::{path::Path, sync::OnceLock};

static CORE: OnceLock<Core> = OnceLock::new();

/// `files`: the app's private folder. `out`: where finished files go.
/// `work`: a folder for the parts of a video. Returns an error text or "".
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_udlhs_anydl_test_Engine_start<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    context: JObject<'a>,
    files: JString<'a>,
    out: JString<'a>,
    work: JString<'a>,
) -> JString<'a> {
    env.with_env(|env| -> Result<_, jni::errors::Error> {
        // Secure torrent trackers use Android's own certificate check, which
        // crashes the app if it was never started.
        rustls_platform_verifier::android::init_with_env(env, context)?;
        let (files, out, work) = (files.to_string(), out.to_string(), work.to_string());
        // The engine and the torrent library keep small caches under HOME.
        std::env::set_var("HOME", &files);
        let mut error = String::new();
        if CORE.get().is_none() {
            match Core::open(Path::new(&files), Path::new(&out), Path::new(&work)) {
                Ok(core) => {
                    let _ = CORE.set(core);
                }
                Err(e) => error = format!("{e:#}"),
            }
        }
        JString::from_str(env, error)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_udlhs_anydl_test_Engine_call<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    message: JString<'a>,
) -> JString<'a> {
    env.with_env(|env| -> Result<_, jni::errors::Error> {
        let message = message.to_string();
        let answer = match CORE.get() {
            Some(core) => core.call(&message),
            None => r#"{"error":"the engine isn't running"}"#.into(),
        };
        JString::from_str(env, answer)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}
