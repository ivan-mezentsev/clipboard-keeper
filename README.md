# Clipboard Keeper

Clipboard Keeper is a menu bar app for macOS 14 or later. Search recently copied
text, preview images, and paste earlier clipboard items into the app you were using.

![Opening Clipboard Keeper from the menu bar and previewing ten clipboard items](docs/demo.gif)

## Get started

1. On an Apple silicon Mac, run this in Terminal to install and open the
   [latest release](https://github.com/ivan-mezentsev/clipboard-keeper/releases/latest).
   Only run it if you trust the release. It removes the app’s quarantine attribute.

   ```sh
   (
     set -e
     tmp=$(mktemp -d)
     trap 'rm -rf "$tmp"' EXIT
     cd "$tmp"
     app="Clipboard Keeper.app"
     curl -fLO https://github.com/ivan-mezentsev/clipboard-keeper/releases/latest/download/Clipboard-Keeper.zip
     ditto -xk Clipboard-Keeper.zip .
     codesign --verify --strict "$app"
     xattr -dr com.apple.quarantine "$app"
     mv "$app" /Applications/
     open "/Applications/$app"
   )
   ```

2. Copy something, then click the menu bar icon to see your history.
3. To paste automatically, open **Settings → General → Open Accessibility Settings…**
   and allow Clipboard Keeper. Without this permission, select an item and press
   **⌘V** to paste it yourself.

For keyboard access, press **⇧⌘V**. Hold Shift and Command while you browse with
the arrow keys, then release both to paste. Press **Esc** to cancel.

The [user guide](docs/features.md) covers search, shortcuts, previews, and
[how history is saved](docs/features.md#save-history).

## Build from source

Install the Xcode Command Line Tools and rustup. The repository pins Rust 1.101.0
in [rust-toolchain.toml](rust-toolchain.toml).

Use a code signing certificate with its private key in your macOS keychain.
List the available identities, then copy the fingerprint of your Apple Development
certificate into `.signing-identity`. Git ignores this file.

```sh
security find-identity -v -p codesigning
```

Run the build script from the repository root. You can also set
`CODE_SIGN_IDENTITY` to override the file.

```sh
./scripts/build-app.sh
```

The script signs and verifies `target/release/Clipboard Keeper.app` and creates
`target/release/Clipboard-Keeper-<arch>.zip`.

> [!IMPORTANT]
> Quit Clipboard Keeper before replacing the app. Use the same signing identity
> for each build. A change in keychain access can cause saved history to reset.

## Development checks

```sh
cargo fmt --all --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
./scripts/check-ui.sh sr-Latn
```

The UI check runs in a logged-in macOS session with sample data and a private
pasteboard. It writes screenshots to `target/ui/`. Omit the language argument
to run it in English.

## License

[MIT](LICENSE)
