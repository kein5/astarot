//! Only validated, live microphone parts are queued here. Partial and final
//! replies share a caption-only destination, separate from chat delivery.
use super::*;
use std::time::Instant;

fn transcript(mut rx: impl Read) -> io::Result<(&'static str, String)> {
    let mut status = [0];
    rx.read_exact(&mut status)?;
    let state = match status[0] {
        0 => "partial",
        1 => "final",
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    Ok((state, screen::read_text(rx)?))
}

impl Session {
    pub(super) fn recognize(self: &Arc<Self>, core: &Arc<Core>) -> Result<(), Fault> {
        // A single 200 ms RVC block can supply ten parts in one burst.
        let (tx, rx) = mpsc::sync_channel::<(Instant, Vec<u8>)>(10);
        self.recognition.set(tx).map_err(|_| Fault::Busy)?;
        let owner = Arc::downgrade(core);
        let weak = Arc::downgrade(self);
        let namespace = self.namespace.clone();
        std::thread::Builder::new()
            .name("plugin-recognition".into())
            .spawn(move || {
                let mut revision = 0;
                let mut item = 0;
                while let Ok((stamp, bytes)) = rx.recv() {
                    let Some(session) = weak.upgrade() else { break };
                    let current = || {
                        session.active()
                            && owner
                                .upgrade()
                                .is_some_and(|c| c.voice().is_some_and(|v| !v.muted()))
                    };
                    if !current() || stamp.elapsed() > Duration::from_millis(400) {
                        session.stop();
                        break;
                    }
                    let Ok((state, text)) =
                        session.exchange(Duration::from_secs(2), move |tx, rx| {
                            pcm().write(tx, &bytes)?;
                            transcript(rx)
                        })
                    else {
                        break;
                    };
                    if !current() {
                        session.stop();
                        break;
                    }
                    let Some(core) = owner.upgrade() else { break };
                    revision += 1;
                    session.caption(&core, text, revision, state, item);
                    if state == "final" {
                        item += 1;
                    }
                }
                if let Some(core) = owner.upgrade() {
                    core.discard_overlay_captions("plugin", &namespace);
                }
            })
            .map_err(|_| Fault::Exit)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_partial_and_final_replies_and_bound_text() {
        assert_eq!(
            transcript(&b"\0\x02\0\0\0hi"[..]).unwrap(),
            ("partial", "hi".to_owned())
        );
        assert_eq!(
            transcript(&b"\x01\x02\0\0\0hi"[..]).unwrap(),
            ("final", "hi".to_owned())
        );
        assert!(transcript(&b"\x02\0\0\0\0"[..]).is_err());
        assert!(transcript(&b"\0\xff\xff\xff\xff"[..]).is_err());
        assert!(transcript(&b"\x01\x01\0\0\0\xff"[..]).is_err());
    }
    #[test]
    fn audio_ai_accepts_only_mic_and_one_declared_output() {
        for (kind, target, port) in [
            ("audio.convert", "core.rvc", "audio"),
            ("audio.recognize", "core.caption", "text"),
        ] {
            let (mut g, e) = super::super::tests::wired(kind, "core.mic", target);
            g.edges[1].from[1] = port.into();
            g.edges[1].to[1] = port.into();
            assert!(route(&g, "worker", &e).is_ok());
            g.nodes[0].kind = "core.speaker".into();
            assert_eq!(route(&g, "worker", &e), Err(Refusal::Input));
            g.nodes[0].kind = "core.mic".into();
            g.nodes[2].kind = "core.chatbox".into();
            assert_eq!(route(&g, "worker", &e), Err(Refusal::Output));
        }
    }
}
