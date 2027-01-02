# Security Policy & Hardening

Because a clipboard manager sees almost everything you copy, `open-clipboard` is designed to minimize data exposure, protect secrets, and harden every local and network boundary.

---

## Security Architecture & Hardening

### 1. Clipboard Privacy & Password Managers
- **Password manager exclusion**: clipboard entries flagged as sensitive by password managers (KeePass, Bitwarden, 1Password, etc.) are skipped immediately and never stored in RAM or on disk:
  - **Windows**: `ExcludeClipboardContentFromMonitorProcessing` and `Clipboard Viewer Ignore`
  - **Linux (Wayland & X11)**: `x-kde-passwordManagerHint`
  - On Windows and X11 the mark is checked before and after reading; on X11, a clipboard owner that doesn't answer the check counts as a password manager.
- **Ephemeral history by default**: `persist_history` is **off** by default — unpinned clipboard entries live only in memory and are discarded on exit. Only explicitly pinned entries are saved unless you opt in to persisting the full history.
- **Safe clipboard restore**: when inserting an emoji, `open-clipboard` restores the clipboard content it last saw afterward, using a generation counter (`RESTORE_GEN`) so a newer copy or pick made in the meantime is never overwritten. If the last copy came from a password manager, nothing is restored, so the secret is never put back.

### 2. Data at Rest & Credential Storage
- **OS credential store for API keys**: GIPHY and KLIPY API keys are stored exclusively in the operating system's credential manager via `keyring-core` (**Windows Credential Manager** on Windows; **Secret Service / KWallet / GNOME Keyring** on Linux). Keys are never written to `config.json` and are never displayed again in plain text in the UI.
- **Windows DPAPI encryption (fail-closed)**: on Windows, `history.bin` is encrypted per-user with the Windows Data Protection API (`CryptProtectData` / `CryptUnprotectData` with `CRYPTPROTECT_UI_FORBIDDEN` and an `OCDP` header). Legacy unencrypted files are migrated automatically on the next save; if DPAPI encryption ever fails, `open-clipboard` logs an error and refuses to fall back to plaintext.
- **Restrictive Unix permissions & atomic writes**:
  - Data directory (`~/.local/share/open-clipboard/`): created and enforced as `0700` (owner-only).
  - Sensitive files (`history.bin`, `portal-restore-token`, `recent.json`, `recent_gifs.json`, `gif_rate_limits.json`): written atomically via temporary file + `fsync` + `rename` and created directly with `0600` permissions (`OpenOptionsExt::mode(0o600)`) on Unix. `config.json` is also written atomically.
- **Unreadable history**: if `history.bin` cannot be read (DPAPI failure, format change), it is moved aside as `history.bin.bak-<unix time>` instead of being overwritten; the two newest backups are kept. A `history.bin` or `config.json` that can't even be opened (locked, missing permissions) is moved aside the same way before the first save.
- **Ordered atomic writes**: history snapshots are written on a dedicated serialized writer thread with an explicit `flush()` on application exit to prevent concurrent write races or partially written files.

### 3. Local IPC Hardening
- **Owner-only Unix socket**: on Linux/Unix, the single-instance IPC socket is created inside `$XDG_RUNTIME_DIR` (falling back to the `0700` data directory) with `0600` permissions — never in a world-accessible abstract namespace or shared `/tmp` directory.
- **Owner-only Windows named pipe**: on Windows, the local named pipe is named using the current user's actual SID (`open-clipboard-<SID>.sock`) and protected with an explicit SDDL security descriptor (`D:P(A;;GA;;;<SID>)(A;;GA;;;SY)`) granting access only to the current user and SYSTEM.
- **Timeouts, size cap & command allowlist**: IPC connections on both Unix and Windows enforce a 500 ms read timeout and a strict 128-byte payload limit (`MAX_CMD_BYTES`). Only four fixed control commands (`toggle`/`clipboard`, `emoji`, `settings`, `quit`) are accepted; all other input is ignored.

### 4. Network & Remote Media Hardening (GIFs)
- **HTTPS-only & host allowlist**: API endpoints (`https://api.giphy.com`, `https://api.klipy.com`) and all returned GIF preview/download URLs are strictly validated to use `https://` on GIPHY or KLIPY domains (`giphy.com`, `klipy.com`, `klipy.co` and subdomains, with no userinfo or custom ports). HTTP redirects are followed manually (at most 3): each target is checked against the same allowlist before it is requested, so no other host is ever contacted. Environment-variable base URL overrides (`OC_GIPHY_BASE`, `OC_KLIPY_BASE`) exist only in `#[cfg(test)]` builds and are compiled out of release binaries.
- **TLS verification & timeouts**: all HTTP requests use standard TLS verification (SChannel / `PlatformVerifier` on Windows; system roots on Linux) with a 20-second global timeout.
- **Path-traversal & payload validation**: GIF IDs are sanitized to ASCII alphanumeric characters (maximum 64 characters) both when parsing API responses and again before writing to the cache folder, protecting against tampered `recent_gifs.json` files on disk. Downloaded GIFs are validated to start with `GIF87a`/`GIF89a` magic bytes before being written atomically to the cache.
- **Decompression-bomb & disk-usage limits**:
  - HTTP response bodies capped at **32 MiB**.
  - GIF preview decoding bounded to **2048×2048 px**, **64 MiB** allocator limit, and **80 frames**.
  - Clipboard text/image capture and decoding bounded on **all platforms** (Wayland, X11, Windows) to **64 MiB** payloads, **8192×8192 px**, and **128 MiB** allocator limit.
  - Disk cache automatically pruned to the **40** most recently used GIF files.
- **Secret redaction**: API keys are redacted from HTTP error strings before display, and debug logging (`OC_DEBUG` or `open-clipboard debug on`) uses an allowlist of UI events and never records key presses, typed or inserted text, search queries, API keys, GIF data or clipboard/paste payloads. The debug log file (`debug.log` in the data directory) is created with `0600` permissions on Unix and starts fresh once it passes 10 MiB.

### 5. OS & Desktop Integration Hardening
- **Bounded Wayland clipboard I/O**: Wayland pipe reads are capped at **64 MiB** (`MAX_BYTES`), and concurrent clipboard pipe reader/writer threads are capped at **8** (`MAX_IO_THREADS`) to prevent a misbehaving or malicious application from exhausting threads or memory.
- **Least-privilege input injection**: on Wayland, auto-paste prefers the sandboxed `xdg-desktop-portal` RemoteDesktop interface with explicit user consent and a revocable restore token. When using the optional `/dev/uinput` fallback, the documentation recommends a dedicated `uinput` group rather than `input` so the user session does not gain keystroke-reading access to physical keyboards.
- **Safe `.desktop` & KWin config writes**:
  - `.desktop` `Exec=` paths are quoted per the Desktop Entry spec (`"`, `\`, `$`, `` ` `` escaped, backslashes doubled for the string level, `%` written as `%%`) and control characters are dropped.
  - KDE `kwinrulesrc` updates take KConfig's own `kwinrulesrc.lock`, so concurrent saves by KWin or System Settings are not lost, and are written atomically via temp file + `rename` (through to the target if the file is a symlink).
- **Debug-only font override**: `OC_SIP_FONT` is compiled only in debug builds, never in release binaries.
- **Memory safety**: written in Rust; the small `unsafe` FFI surface (Win32 clipboard, DPAPI, SID/SDDL, monitor queries, hotkeys, and `libc::poll`) is kept minimal and bounds-checked (including validating `GlobalSize` before reading Windows clipboard memory).

---

## Reporting a Vulnerability

If you discover a security vulnerability in `open-clipboard`:

1. **Please do not open a public GitHub issue** with exploit details.
2. Report it privately via [GitHub Security Advisories](https://github.com/SebastianK90/open-clipboard/security/advisories/new) on this repository.
3. Include as much detail as possible (OS/desktop environment, version, reproduction steps, and impact).

We will acknowledge reports promptly and work on a fix before public disclosure.
