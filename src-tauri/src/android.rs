use jni::{
    EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    jni_mangle,
    objects::{JClass, JObject},
};

#[jni_mangle("com.virya.tauri_app.MainActivity")]
pub fn init_tls<'local>(
    mut environment: EnvUnowned<'local>,
    _activity: JObject<'local>,
    context: JObject<'local>,
) {
    environment
        .with_env(|env| rustls_platform_verifier::android::init_with_env(env, context))
        .resolve::<ThrowRuntimeExAndDefault>();
}

#[jni_mangle("com.virya.tauri_app.MainActivity")]
pub fn init_youtube<'local>(
    mut environment: EnvUnowned<'local>,
    _activity: JObject<'local>,
    extractor: JClass<'local>,
) {
    environment
        .with_env(|env| crate::youtube_resolver::android::init(env, extractor))
        .resolve::<ThrowRuntimeExAndDefault>();
}
