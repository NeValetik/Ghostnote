# Ghostnote Plugin Format (DSPF v1)

DSPF is an open-source, C-ABI compatible dynamic plugin format designed for **Ghostnote**. Plugins can be authored in **Rust** (using the safe `dspf-api` SDK) or in any language with C FFI (**C, C++, Zig, Nim**) and compiled into a standard shared library (`.dll` on Windows, `.so` on Linux, `.dylib` on macOS, or renamed `.dspf`).

---

## 1. Discovery & Loading

At startup (or when clicking **Rescan plugins/ Folder**), Ghostnote scans the `plugins/` directory for shared libraries matching the platform extension (`.dll` / `.so` / `.dylib` / `.dspf`) and resolves a single C symbol:

```c
const DspfPluginDescriptor* dspf_get_descriptor(void);
```

The host verifies `descriptor->abi_version == 1` (`DSPF_ABI_VERSION`). Any plugin with a mismatched ABI version is safely rejected without instantiating it.

---

## 2. C-ABI Layout (`abi_version = 1`)

```c
typedef enum {
    DSPF_CATEGORY_INSTRUMENT = 0,
    DSPF_CATEGORY_EFFECT     = 1,
} DspfCategory;

typedef enum {
    DSPF_EVENT_NOTE_ON       = 0,
    DSPF_EVENT_NOTE_OFF      = 1,
    DSPF_EVENT_ALL_NOTES_OFF = 2,
    DSPF_EVENT_PARAM_CHANGE  = 3,
} DspfEventKind;

typedef struct {
    uint32_t sample_offset; // 0..frames inside current audio block
    uint32_t kind;          // DspfEventKind
    uint8_t  note;          // MIDI 0..127
    uint8_t  _pad[3];
    float    velocity;      // 0.0..1.0
    uint32_t param_id;
    float    param_value;
} DspfEvent;

typedef struct {
    float sample_rate;
    float bpm;
    bool  is_playing;
} DspfHostInfo;

typedef struct {
    uint32_t    id;
    const char* name;
    const char* unit;
    float       min;
    float       max;
    float       default_value;
} DspfParamInfoC;

typedef void* DspfHandle;

typedef struct {
    uint32_t    abi_version;
    const char* id;       // Reverse-DNS unique ID, e.g. "org.example.fm-bell"
    const char* name;     // Display name
    const char* vendor;
    const char* version;
    uint32_t    category; // DspfCategory

    DspfHandle (*create)(float sample_rate);
    void       (*destroy)(DspfHandle handle);
    void       (*reset)(DspfHandle handle, float sample_rate);
    uint32_t   (*param_count)(DspfHandle handle);
    bool       (*param_info)(DspfHandle handle, uint32_t index, DspfParamInfoC* out);
    float      (*get_param)(DspfHandle handle, uint32_t id);
    void       (*set_param)(DspfHandle handle, uint32_t id, float value);
    void       (*process)(
        DspfHandle handle,
        float* left,
        float* right,
        uint32_t frames,
        const DspfEvent* events,
        uint32_t event_count,
        const DspfHostInfo* host
    );
} DspfPluginDescriptor;
```

`unit` is what the value is measured in, such as `"Hz"` or `"dB"`. A parameter that is a choice names its
values there instead, separated by bars: `"Off|On"` or `"Low|Medium|High"`. Its `min` is 0, its `max` is the
number of choices less one, and hosts show a list instead of a knob.

---

## 3. Real-Time Threading Rules

- `create` and `destroy` are called on a non-realtime thread.
- `process`, `reset`, and `set_param` are called exclusively on the audio thread for a given `DspfHandle` (no concurrent calls on the same handle).
- `process` **must not** allocate heap memory, lock mutexes, or perform disk/network I/O.
- For `Instrument` plugins, `left` and `right` are zeroed before `process`. Add or write generated stereo samples into `left[0..frames]` and `right[0..frames]`.
- For `Effect` plugins, `left` and `right` contain input audio to modify in-place.

---

## 4. Writing a Plugin in Rust

1. Create a `cdylib` crate depending on `dspf-api`.
2. Implement `dspf_api::DspfPlugin` for your struct.
3. Call `export_dspf_plugin!(...)` to generate panic-safe C-ABI bindings automatically.

See [`crates/example-plugin/src/lib.rs`](../crates/example-plugin/src/lib.rs) for a complete 2-operator FM Bell synthesizer plugin.

```bash
cargo build --release -p dspf-fm-bell
# Windows: copy target\release\dspf_fm_bell.dll plugins\
# Linux:   cp target/release/libdspf_fm_bell.so plugins/
# macOS:   cp target/release/libdspf_fm_bell.dylib plugins/
```
