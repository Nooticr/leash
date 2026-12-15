# Working on the extension

```bash
cd editors/vscode
npm install
npm run build              # dist/extension.js, one file
cargo build --release      # at the root: the analyzer the tests start
xvfb-run -a npm test       # downloads VS Code, runs test/suite.js and test/missing.js in it
npm run package            # leash.vsix
```

On a machine with a screen, `npm test` runs without `xvfb-run`.

`node test/shoot.js` (with `LEASH_SHOT=out.png`, under `xvfb-run -s "-screen 0 1440x900x24"`)
takes the picture in `images/editor.png`.

To try the package: `code --install-extension leash.vsix`.

## Publishing

The publisher is `nooticr`. Both stores take the same `leash.vsix`:

```bash
npx vsce publish --packagePath leash.vsix -p "$VSCE_PAT"     # VS Code Marketplace
npx ovsx publish leash.vsix -p "$OVSX_PAT"                   # Open VSX (VSCodium, Cursor, Windsurf…)
```

Raise `version` in `package.json` and add to `CHANGELOG.md` before each
release. The workflow `.github/workflows/vscode.yml` does both on a tag
`vscode-v<version>`, with the secrets `VSCE_PAT` and `OVSX_PAT`.
