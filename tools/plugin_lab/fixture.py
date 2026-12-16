"""The only child used by the lab. Standalone so isolated Python needs no imports from disk beyond stdlib."""

import json
import sys
import time


def receive():
    size = int.from_bytes(sys.stdin.buffer.read(4), "big")
    if not 0 < size <= 65536:
        raise ValueError
    return json.loads(sys.stdin.buffer.read(size))


def send(kind, **fields):
    data = json.dumps(dict(type=kind, run=run, **fields), ensure_ascii=False).encode()
    sys.stdout.buffer.write(len(data).to_bytes(4, "big") + data)
    sys.stdout.buffer.flush()


def main():
    global run
    fault = sys.argv[1]
    hello = receive()
    run = hello["run"]
    send("ready", major=2 if fault == "version" else 1, minor=0)
    start = receive()
    send("started")
    while True:
        msg = receive()
        if msg["type"] == "stop":
            send("stopped")
            return
        if fault == "hang":
            time.sleep(60)
        if fault == "truncate":
            sys.stdout.buffer.write(b"\x00\x00\x00\x08{")
            return
        if fault == "oversize":
            sys.stdout.buffer.write(b"\xff" * 4)
            return
        text = msg["text"]
        if start["mode"] == "trim":
            text = text.rstrip(" ")
        send("result", seq=msg["seq"] + (fault == "sequence"), text=text)


if __name__ == "__main__":
    main()
