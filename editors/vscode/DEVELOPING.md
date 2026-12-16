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
takes the picture in `images/editor.png`. With `LEASH_SHOT_SCRIPT=shot-flow.js`
it takes the workflow view instead (`LEASH_SHOT_VIEW=plan`, `images/workflow.png`),
or a run (`LEASH_SHOT_VIEW=run` and `LEASH_SHOT_JOURNAL`, a journal of
`examples/welcome`, `images/run.png`). With `LEASH_SHOT_SCRIPT=shot-debug.js`
it plays a test of `examples/welcome` in the debugger, stopped at its
question (`images/debug.png`).

The debugger is `leash dap`; `test/suite.js` starts it with
`vscode.debug.startDebugging`, stops at a breakpoint and goes on to the end.
`tests/dap.rs`, at the root, drives it with the protocol's messages.

The views are `graph.js`: `page` writes the webview's HTML, `draw` the flow
from the JSON. Both run without VS Code, and `test/suite.js` checks them on a
sample plan and run.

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
