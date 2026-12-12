# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| 0.1.x | Yes |

## Reporting a Vulnerability

Please do not open a public GitHub issue for security vulnerabilities.

Use GitHub's **Private Vulnerability Reporting** feature on this repository (Security -> Advisories -> Report a vulnerability) so the issue can be assessed and fixed before disclosure.

Please include:
- A clear description of the issue and its impact
- Reproduction steps, a malformed input or HTTP request, or a proof of concept
- Affected version or commit hash

I aim to acknowledge reports within 48 hours and provide a fix or mitigation plan as quickly as possible.

## Security Model

- **Network surface:** `tachyon serve` binds to `127.0.0.1` by default and is intended to sit behind a reverse proxy or API gateway for TLS, authentication, per-client rate limiting, and blocking public access to `/metrics`.
- **HTTP hardening:** Request lines require an exact 3-token origin-form target (`METHOD /target HTTP/1.0|1.1`, rejecting malformed lines with `400`), header sizes, query parameter counts, filter items, and methods are strictly bounded (`405` with `Allow`, `414`, `431`, `501` on `Transfer-Encoding`), non-zero `Content-Length` forces `Connection: close`, `--cors-origin` is validated against whitespace and control-character injection, and admission control sheds stale queued requests under overload.
- **Container & supply-chain hardening:** The Docker image is `FROM scratch` running as `65534:65534`, [compose.yml](compose.yml) enforces `read_only: true`, `cap_drop: [ALL]`, `no-new-privileges:true`, and strict 64-hex `sha256` digest verification on downloaded shards. All GitHub Actions workflows pin third-party actions to full commit SHAs and run `cargo clippy -D warnings` alongside CodeQL.
- **Build input hardening:** `--dump` enforces a 64 MB cap per decompressed zstd frame and per input line, `--pbf` bounds blob and header sizes, and `--txt` rejects non-UTF-8 inputs and unbalanced quotes with explicit line errors.
- **Shard files:** Shard files (`*.idx`) are read-only, memory-mapped, and validated on open (`Shard::open` verifies section bounds, alignment, metadata lengths, and monotonic offset tables). Only serve shards built from trusted data sources; untrusted shard files are outside the threat model for production servers, though parser bugs and panics are still treated as security bugs.
- **Privacy:** Tachyon logs no search text, coordinates, or client IP addresses.
