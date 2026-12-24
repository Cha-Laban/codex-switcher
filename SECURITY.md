# Security

Do not include real auth.json, exported accounts, tokens, emails or private WebDAV addresses in issues or logs. Use synthetic fixtures. Use only accounts you are authorized to manage.

The application stores account records locally. The legacy WebDAV/NAS sync is removed. Deleting the app does not remove past exports or data previously uploaded by older versions. Windows DPAPI protects local.dat; macOS uses a per-device Keychain key and authenticated AES-GCM. Portable password-protected backups use Argon2id and AES-GCM. Official client files and explicitly exported plain JSON may remain sensitive.
