use jni::{objects::{JClass, JString}, sys::jint, JNIEnv};
use std::sync::OnceLock;
use tokio::{net::TcpListener, runtime::Runtime};

// Keep Tokio and the bound socket alive across Activity recreation.
static RUNTIME: OnceLock<Runtime> = OnceLock::new();

#[no_mangle]
pub extern "system" fn Java_cc_encollab_MainActivity_startClient(
    mut env: JNIEnv,
    _: JClass,
    directory: JString,
    token: JString,
) -> jint {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let path: String = env.get_string(&directory).ok()?.into();
        let secret: String = env.get_string(&token).ok()?.into();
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
