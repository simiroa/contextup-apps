# ag-psd 0.3.0 (vendored)

Source: the `ag-psd` 0.3.0 crate from crates.io (MIT, https://github.com/Vasyanator/ag-psd-rs).
Only `src/` and `LICENSE` were copied; `Cargo.toml` was rewritten.

## Changes

1. `src/additional_info/mod.rs`: removed the `("vmsk", "vsms")` entry of the key alias table.
   There is no handler registered as `vsms`, so with that entry every `vmsk` block was looked up
   as `vsms`, found no handler and was skipped: no PSD kept its vector masks. The other direction,
   `("vsms", "vmsk")`, stays. The vectorizer's tests cover this.
2. `src/reader.rs`: `read_ascii_string` and `read_unicode_string_with_length[_le]` reserve at most what
   the file still holds. A damaged length made them panic (capacity overflow), and the app's release
   build aborts on a panic.
3. `src/engine_data.rs`: removed the `eprintln!` for an invalid token (the token is still skipped).
4. `Cargo.toml`: `test = false`, `doctest = false`.

Drop this folder when a published release reads vector masks.
