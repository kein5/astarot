# Plugin API reference

In ASTAROT 0.12.0, a plugin adds nodes to a workflow. The package declares the executable, node types and permissions in `plugin.json`. ASTAROT runs the executable as a separate process.

## Build a dictionary plugin

Use the [bundled CLI](../features/cli) in file mode (the default). This example requires Cargo and a Rust compiler that supports the 2024 edition. Start in a writable folder with no `my-dictionary` subfolder.

```sh
astarot-cli plugin doctor
astarot-cli plugin init my-dictionary
cd my-dictionary
```

Review the generated source and dependencies before running them. Native text plugins run with your account's permissions. Fetching dependencies requires network access unless Cargo has cached them.

```sh
cargo fetch --locked
cargo test --workspace --locked --offline
cargo build --release --locked --offline --target-dir target
cargo run --example stage --locked --offline
astarot-cli plugin validate package
astarot-cli plugin pack package dictionary.astarot-plugin
astarot-cli plugin validate dictionary.astarot-plugin
```

`stage` creates `package/plugin.json` with hashes for the executable and dictionary. Change the example ID in `plugin.json.example` before distribution. Move the old `package` folder and archive aside before rebuilding.

| Command | What it does |
| --- | --- |
| `plugin doctor` | Report the OS, architecture and whether Cargo and rustc are on PATH. |
| `plugin init DIRECTORY` | Create the dictionary project with a local Rust SDK in a new or empty folder. |
| `plugin validate PATH` | Check a folder or archive against host requirements without running the plugin. |
| `plugin pack FOLDER OUTPUT.astarot-plugin` | Package the manifest, executable and declared files for offline installation. |

These commands run without a live connection. Users [register the package and approve permissions](../features/plugins) in ASTAROT.

## Manifest fields

Put `plugin.json` at the package root. Use the [manifest schema](https://github.com/kein5/astarot/blob/v0.12.0/docs/internals/plugin.schema.json) to check the structure, then run `plugin validate` to check the actual files.

For a minimal Linux x86-64 package, put this manifest and the built `rust_prefix` executable in a separate empty directory. This version uses the default prefix without a dictionary.

```json
{
  "id": "org.example.prefix",
  "version": "1",
  "license": "MIT",
  "os": "linux",
  "arch": "x86_64",
  "program": "rust_prefix",
  "protocol": 2,
  "kind": "text.final",
  "nodes": [
    { "id": "prefix_replace", "name": "Prefix", "kind": "text.final" }
  ]
}
```

| Field | Meaning and limits |
| --- | --- |
| `id` | Package identifier. Start with an ASCII letter or digit. Use up to 64 ASCII letters, digits or `._-+`. ASTAROT reserves `org.astarot.prefix`. |
| `version`, `license`, `program` | Required tokens with the same character rules. Use the executable filename for `program`, including `.exe` on Windows. |
| `os`, `arch` | Target OS and CPU, for example `linux` and `x86_64`. |
| `protocol`, `kind` | Protocol number and package kind. Protocol 1 implies one `text.final` node. Protocol 2 supports text transforms and sinks. Protocol 3 also supports inputs, events, resident processes and media. |
| `nodes` | For protocols 2 and 3, declare 1 to 32 nodes with unique `id`, display `name` and node `kind`. Optional fields include `description`, `category`, `params` and event subscriptions (`events`). |
| `program_sha256`, `files` | Optional in protocols 2 and 3. Give the executable digest and up to 64 data files, each with a relative `path` and `sha256`. Use 64 lowercase hex digits per digest. |
| `capabilities` | Protocol 3 permissions. Include the minimum grants below without duplicates. |
| `actions` | Up to 16 parameterless actions. Require `resident` and `actions`. Supply `id` and `label`. Set `vr_menu` to true only for actions safe to run from VR. |

### Node parameters

Each `nodes[].params` entry declares `key`, `label`, `type` and `default`. Use `string` for text, `int` or `float` for numbers, `bool` for a switch and `select` for a list of `value` and `label` pairs in `options`. The default must match an option for `select`.

Each node accepts up to 32 parameters. Never put secrets in them.

## Node kinds and minimum permissions

Choose `nodes[].kind` from the [compatibility table](https://github.com/kein5/astarot/blob/v0.12.0/docs/internals/plugin-compatibility.json). The package kinds `resident` and `media` cannot be node kinds.

| Node | Protocol | Minimum capabilities | Data flow |
| --- | --- | --- | --- |
| `text.final` | 1, 2, 3 | None | Transform final text. |
| `text.sink` | 2, 3 | None | Consume final text without returning text. |
| `text.input` | 3 | `resident`, `input` | Supply incoming text for captions or logs only. |
| `event.source` | 3 | `resident`, `event` | Emit events. |
| `event.sink` | 3 | `resident`, `event` | Receive events. |
| `audio.tts` | 3 | `synthesis` | Turn text into speech. |
| `audio.post` | 3 | `post_speech` | Process synthesized audio. |
| `audio.mic` | 3 | `live_voice` | Process microphone audio during voice conversion. |
| `screen.region` | 3 | `window_region` | Read text from a region the user confirms. |
| `audio.recognize` | 3 | `audio_ai` | Transcribe audio. |
| `audio.convert` | 3 | `audio_ai` | Convert one voice to another. |

## Process input and output

### One-shot text

ASTAROT starts a process per sentence and writes one UTF-8 JSON line to standard input. For the dictionary example, send this request.

```json
{"node":"prefix_replace","text":"vrchat","params":{"prefix":"[TAG] ","repeat":1,"uppercase":false,"position":"start"}}
```

The plugin applies `data/dict.tsv` and writes this result to standard output.

```json
{"text":"[TAG] VRChat"}
```

A sink returns `{}`. Limit each direction to 65,536 bytes and exit with code 0 within two seconds. A chain of up to four stages shares six seconds.

The [Rust SDK](https://github.com/kein5/astarot/tree/v0.12.0/native/plugin-sdk) provides `run_transform` for replacements and `run_sink` for output only. Use `run_router` with `node_id()` to dispatch requests for multiple nodes. Read parameters with `param_str`, `param_i64`, `param_f64` or `param_bool`. Use `read_bundled_string` for packaged UTF-8 files.

### Resident processes

With `resident` permission, exchange one UTF-8 JSON object per line (up to 65,536 bytes).

Reply to `init` with `{"type":"ready"}` within two seconds. Reply to `text` with `result` and to `action` with `action_result`, preserving the request ID. See the [frame examples](https://github.com/kein5/astarot/blob/v0.12.0/docs/internals/plugin-development.md).

### Media

Set the package kind to `media` and declare exactly one media node without bundled data or actions.

The host sends a 32-bit little-endian byte count followed by JSON with `node` and `params`. Audio uses 48 kHz mono PCM16LE in 960-sample ASM1 frames. See the [media protocol](https://github.com/kein5/astarot/blob/v0.12.0/docs/spec/external-interfaces.md#media-plugins) for each node's packet format and platform limits.
