use jni::{EnvUnowned, errors::ThrowRuntimeExAndDefault, jni_mangle, objects::JObject};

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
