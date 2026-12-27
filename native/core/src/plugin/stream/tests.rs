use super::*;

#[test]
fn rejects_wrong_rate_and_overlong_stream_before_delivery() {
    for count in [0u32, 1501, u32::MAX] {
        assert!(synthesis(&count.to_le_bytes()[..]).is_err());
    }
    let mut bytes = 1u32.to_le_bytes().to_vec();
    PipeFormat::new(Format::Pcm {
        hz: 16000,
        samples: 320,
    })
    .unwrap()
    .write(&mut bytes, &[0; 640])
    .unwrap();
    assert!(synthesis(bytes.as_slice()).is_err());
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "requires a static C runtime and Landlock ABI 3"]
fn offline_worker_can_echo_but_cannot_read_files_or_open_sockets() {
    use std::{
        fs,
        process::{Command, Stdio},
    };
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("probe");
    fs::write(dir.path().join("secret"), "private").unwrap();
    fs::write(
        dir.path().join("probe.c"),
        r#"
#include <fcntl.h>
#include <sys/socket.h>
#include <unistd.h>
int main(void){
    char buf[4];
    if(open("secret",O_RDONLY)>=0 || open("write",O_CREAT|O_WRONLY,0600)>=0 ||
       socket(AF_INET,SOCK_STREAM,0)>=0 || fork()>=0) return 1;
    return read(0,buf,4)!=4 || write(1,buf,4)!=4;
}"#,
    )
    .unwrap();
    assert!(
        Command::new("cc")
            .current_dir(dir.path())
            .args(["-static", "probe.c", "-o", "probe"])
            .status()
            .unwrap()
            .success()
    );
    let mut cmd = Command::new(&exe);
    cmd.current_dir(dir.path())
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    isolate(&mut cmd, &exe).unwrap();
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"ASM1").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"ASM1");
}
