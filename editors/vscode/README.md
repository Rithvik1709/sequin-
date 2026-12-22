# Sequin for VS Code

Colours, errors as you type, autocomplete, hover, jump to definition, an outline and formatting for `.sqn` files.

## Install

Run this from the main project folder:

```sh
cargo build --release
cd editors/vscode
npx @vscode/vsce package --skip-license -o sequin.vsix
code --install-extension sequin.vsix
```

If `code` is not found, open VS Code, press Cmd+Shift+P and choose "Shell Command: Install 'code' command in PATH".

The extension looks for the `sequin` program in this project's `target` folder, then on your `PATH`. For other projects, set `sequin.path` in the settings to its full path. After changing it, run "Sequin: Restart".

## Other editors

`sequin lsp` is a standard language server, so any editor that supports one can use it. Colours are only made for VS Code so far.
