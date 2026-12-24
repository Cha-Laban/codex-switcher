# Security

Use only accounts you are authorized to manage. Do not include actual auth.json, account exports, tokens, email addresses, WebDAV URLs or passwords in issues or logs.

Local account records are encrypted with Windows DPAPI or a macOS Keychain-protected AES-GCM key. Password-protected exports use Argon2id and AES-GCM. WebDAV is optional and not configured by default; user-configured remote account and backup files contain full credentials in plaintext JSON. Use a private HTTPS endpoint, restrict access, and never share the remote account folder. Plain JSON exports and the official client login file may contain sensitive credentials.
