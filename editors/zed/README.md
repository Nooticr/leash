# Leash for Zed

A Zed extension for [Leash](https://github.com/Nooticr/leash): highlighting,
brackets, indentation and the outline from the tree-sitter grammar in
[`../tree-sitter-leash`](../tree-sitter-leash), and the language server,
`leash lsp`.

```
extension.toml               the extension; the grammar is this repository at editors/tree-sitter-leash
languages/leash/config.toml  the language: `.leash` files, `//` comments, brackets
languages/leash/*.scm        highlights (written by ../tree-sitter-leash/scripts/editor-queries.py),
                             brackets, indents, outline
src/lib.rs                   starts `leash lsp`, with the `leash` found on the PATH
```

## Try it

Install `leash` so that it is on the PATH, then in Zed run
`zed: install dev extension` and choose this directory. Zed builds
`src/lib.rs` itself (it needs Rust installed with `rustup`) and fetches the
grammar from GitHub.

`extension.toml` names the grammar by a commit of this repository:
`rev = "REPLACE_WITH_RELEASE_COMMIT"` is a placeholder. Before installing or
publishing, set it to a full commit that contains `editors/tree-sitter-leash`
(`git rev-parse HEAD` at the release tag).

## Edit it

`languages/leash/highlights.scm` is generated: edit
`../tree-sitter-leash/queries/highlights.scm`, then run
`../tree-sitter-leash/scripts/editor-queries.py`. It differs from that file
only by Zed's names for a few captures (`@comment.doc`, `@property`,
`@variable.special`).

To check the Rust part builds: `cargo build --release --target wasm32-wasip2`
(after `rustup target add wasm32-wasip2`).
