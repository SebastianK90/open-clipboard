# Security Policy & Hardening

Because a clipboard manager sees almost everything you copy, `open-clipboard` is designed to minimize data exposure, protect secrets, and harden every local and network boundary.

---

## Security Architecture & Hardening

### 1. Clipboard Privacy & Password Managers
- **Password manager exclusion**: clipboard entries flagged as sensitive by password managers (KeePass, Bitwarden, 1Password, etc.) are skipped immediately and never stored in RAM or on disk:
  - **Windows**: `ExcludeClipboardContentFromMonitorProcessing` and `Clipboard Viewer Ignore`
  - **Linux (Wayland & X11)**: `x-kde-passwordManagerHint`
- **Ephemeral history by default**: `persist_history` is **off** by default — unpinned clipboard entries live only in memory and are discarded on exit. Only explicitly pinned entries are saved unless you opt in to persisting the full history.
- **Safe clipboard restore**: when inserting an emoji, `open-clipboard` restores your previous clipboard afterward using a generation counter (`RESTORE_GEN`) so a newer copy made in the meantime is never overwritten.

### 2. Data at Rest & Credential Storage
- **OS credential store for API keys**: GIPHY and KLIPY API keys are stored exclusively in the operating system's credential manager via `keyring` (**Windows Credential Manager** on Windows; **Secret Service / KWallet / GNOME Keyring** on Linux). Keys are never written to `config.json` and are never displayed again in plain text in the UI.
- **Windows DPAPI encryption**: on Windows, `history.bin` is encrypted per-user with the Windows Data Protection API (`CryptProtectData` / `CryptUnprotectData` with `CRYPTPROTECT_UI_FORBIDDEN` and an `OCDP` header). Legacy unencrypted files are migrated automatically on the next save.
- **Restrictive Unix permissions**:
  - Data directory (`~/.local/share/open-clipboard/`): created and enforced as `0700` (owner-only).
  - Sensitive files (`history.bin`, `portal-restore-token`): written atomically via temporary file + `rename` with `0600` permissions (owner read/write only).
- **Ordered atomic writes**: history snapshots are written on a dedicated serialized writer thread with an explicit `flush()` on application exit to prevent concurrent write races or partially written files.

### 3. Local IPC Hardening
- **Owner-only Unix socket**: on Linux/Unix, the single-instance IPC socket is created inside `$XDG_RUNTIME_DIR` (falling back to the `0700` data directory) with `0600` permissions — never in a world-accessible abstract namespace or shared `/tmp` directory.
- **Per-user Windows local socket**: on Windows, the local socket is scoped to the current user (`open-clipboard-<USERNAME>.sock`).
- **Timeouts, size cap & command allowlist**: IPC connections enforce 500 ms read/write timeouts (Unix) and a strict 128-byte payload limit (`MAX_CMD_BYTES`). Only four fixed control commands (`toggle`/`clipboard`, `emoji`, `settings`, `quit`) are accepted; all other input is ignored.

### 4. Network & Remote Media Hardening (GIFs)
- **HTTPS-only**: API endpoints (`https://api.giphy.com`, `https://api.klipy.com`) and all returned GIF preview/download URLs are strictly validated to start with `https://`. Environment-variable base URL overrides (`OC_GIPHY_BASE`, `OC_KLIPY_BASE`) exist only in `#[cfg(test)]` builds and are compiled out of release binaries.
- **TLS verification & timeouts**: all HTTP requests use standard TLS verification (SChannel / `PlatformVerifier` on Windows; system roots on Linux) with a 20-second global timeout.
- **Path-traversal prevention**: GIF IDs are sanitized to ASCII alphanumeric characters (maximum 64 characters) both when parsing API responses and again before writing to the cache folder, protecting against tampered `recent_gifs.json` files on disk.
- **Decompression-bomb & disk-usage limits**:
  - HTTP response bodies capped at **32 MiB**.
  - GIF preview decoding bounded to **2048×2048 px**, **64 MiB** allocator limit, and **80 frames**.
  - Clipboard image decoding bounded to **8192×8192 px** and **128 MiB** allocator limit.
  - Disk cache automatically pruned to the **40** most recently used GIF files.
- **Secret redaction in debug logs**: `OC_DEBUG` logging avoids printing API keys or sensitive credentials.

### 5. OS & Desktop Integration Hardening
- **Bounded Wayland clipboard I/O**: Wayland pipe reads are capped at **64 MiB** (`MAX_BYTES`), and concurrent clipboard pipe reader/writer threads are capped at **8** (`MAX_IO_THREADS`) to prevent a misbehaving or malicious application from exhausting threads or memory.
- **Least-privilege input injection**: on Wayland, auto-paste prefers the sandboxed `xdg-desktop-portal` RemoteDesktop interface with explicit user consent and a revocable restore token. When using the optional `/dev/uinput` fallback, the documentation recommends a dedicated `uinput` group rather than `input` so the user session does not gain keystroke-reading access to physical keyboards.
- **Safe `.desktop` & KWin config writes**:
  - `.desktop` `Exec=` paths escape `"`, `\`, `$`, and `` ` `` and strip control characters (`\n`, `\r`, `\0`).
  - KDE `kwinrulesrc` updates are written atomically via temp file + `rename`.
- **Memory safety**: written in Rust; the small `unsafe` FFI surface (Win32 clipboard, DPAPI, hotkeys, and X11 atom queries) is kept minimal and bounds-checked (including validating `GlobalSize` before reading Windows clipboard memory).

---

## Reporting a Vulnerability

If you discover a security vulnerability in `open-clipboard`:

1. **Please do not open a public GitHub issue** with exploit details.
2. Report it privately via [GitHub Security Advisories](https://github.com/SebastianK90/open-clipboard/security/advisories/new) on this repository.
3. Include as much detail as possible (OS/desktop environment, version, reproduction steps, and impact).

We will acknowledge reports promptly and work on a fix before public disclosure.
