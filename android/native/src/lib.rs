use jni::{objects::{JClass, JString}, sys::jint, JNIEnv};
use std::sync::OnceLock;
use tokio::{net::TcpListener, runtime::Runtime};

// Keep Tokio and the bound socket alive across Activity recreation.
static RUNTIME: OnceLock<Runtime> = OnceLock::new();

#[no_mangle]
pub extern "system" fn Java_cc_encollab_ClientService_startClient(
    mut env: JNIEnv,
    class: JClass,
    directory: JString,
    token: JString,
) -> jint {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let path: String = env.get_string(&directory).ok()?.into();
        let secret: String = env.get_string(&token).ok()?.into();
        let vm = env.get_java_vm().ok()?;
        let target = env.new_global_ref(class).ok()?;
        let _ = encollab_client::managed_ui::ANDROID_CALLBACK.set(Box::new(move |kind, route| {
            let Ok(mut env) = vm.attach_current_thread() else { return; };
            let result: jni::errors::Result<()> = env.with_local_frame(8, |env| {
                let class = JClass::from(env.new_local_ref(target.as_obj())?);
                let kind = env.new_string(kind)?;
                let route = env.new_string(route)?;
                env.call_static_method(class, "onClientEvent", "(Ljava/lang/String;Ljava/lang/String;)V",
                    &[jni::objects::JValue::Object(kind.as_ref()), jni::objects::JValue::Object(route.as_ref())])?;
                Ok(())
            });
            if result.is_err() { let _ = env.exception_clear(); }
        }));
        let runtime = Runtime::new().ok()?;
        let (listener, app, port) = runtime.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.ok()?;
            let addr = listener.local_addr().ok()?;
            let app = encollab_client::managed_ui::android_router(path.into(), addr, secret)
                .await.ok()?;
            Some((listener, app, addr.port()))
        })?;
        RUNTIME.set(runtime).ok()?;
        RUNTIME.get()?.spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Some(jint::from(port))
    })).ok().flatten().unwrap_or(0)
}

#[no_mangle]
pub extern "system" fn Java_cc_encollab_ClientService_setActive(
    _: JNIEnv, _: JClass, active: jni::sys::jboolean,
) {
    encollab_client::managed_ui::ANDROID_ACTIVE.send_replace(active != 0);
}
