# VR keyboard input reference

Use [protocol 2](https://github.com/kein5/astarot/blob/9587a3907bb14290b7e4b6254de3a8de854e95d5/docs/internals/vr-keyboard-protocol.md) to send text from a VR keyboard to ASTAROT when the user confirms it. Both apps run on the same machine under the same OS account. The receiver checks the account and can accept input from other processes under that account.

In ASTAROT 0.12.0, add **TRIMASEL input** (`core.trimasel_input`) to the [workflow](../features/io-flow), connect it to the desired destination, turn it on and apply the workflow. This input works independently of live CLI control.

## Connect and verify the receiver

Open a fresh connection for each confirmation. Wait for ASTAROT to send its greeting. If any check fails, close the connection without sending text.

### Windows

1. Read `%LOCALAPPDATA%\ASTAROT\trimasel-input.nonce` each time. Expect exactly 32 lowercase ASCII hexadecimal digits with no newline.
2. Open `\\.\pipe\astarot-trimasel-input-<SID>` for reading and writing. Replace `<SID>` with the current user's SID. Use `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION` and verify that the pipe owner matches that SID.
3. Check that `protocol` is the number `2` and `ready` is the boolean `true`. Compare the greeting's `nonce` string with the file contents in constant time.

### Linux

Connect to the Unix stream socket at `$XDG_RUNTIME_DIR/astarot/trimasel-input.sock`. Use an absolute runtime path. Check that the peer UID from `SO_PEERCRED` matches your effective UID. The greeting is `{"protocol":2,"ready":true}`. Linux uses no nonce.

## Send one message and read the reply

Each frame is a UTF-8 JSON object followed by LF. Read through LF even when a frame arrives in parts. The receiver allows one second for the exchange. The greeting and reply each fit in 1,024 bytes. The input limit is 262,144 bytes including JSON syntax and escapes. These sizes exclude the final LF.

Send one frame with both string fields. This example sends two lines of text in a single frame.

```json
{"kind":"input","text":"A\nB"}
```

Keep `kind` set to `"input"`. ASTAROT rejects empty text, whitespace alone and text containing NUL. Read the reply and close the connection.

| Result | Meaning |
| --- | --- |
| `{"ok":true}` | ASTAROT queued the text. Translation, speech and VRChat delivery depend on the workflow. |
| `{"ok":false,"reason":"busy"}` | ASTAROT rejected the input because the queue was full. See the [rejection reasons](https://github.com/kein5/astarot/blob/9587a3907bb14290b7e4b6254de3a8de854e95d5/docs/internals/vr-keyboard-protocol.md#interpret-the-result). |
| Write error or no readable reply after writing starts | ASTAROT may already have queued the text. Automatic retries can duplicate it. |
