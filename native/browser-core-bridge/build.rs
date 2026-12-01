// The voice stand-in of the core's tests (native/core/tests/common/fake_voice.rs) names the RVC
// and VOICEVOX worker stand-ins those tests build (`CARGO_BIN_EXE_fake-rvc-worker`,
// `CARGO_BIN_EXE_fake-voicevox-worker`). The integration tests never start either worker, so
// here they name nothing. A test that needs a package with the VOICEVOX worker puts a file in its
// place under the app folder instead (fake_voice.rs).
fn main() {
    println!("cargo:rustc-env=CARGO_BIN_EXE_fake-rvc-worker=");
    println!("cargo:rustc-env=CARGO_BIN_EXE_fake-voicevox-worker=");
}
