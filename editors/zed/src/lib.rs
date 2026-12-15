//! The Zed extension for Leash. Highlighting comes from the tree-sitter
//! grammar (editors/tree-sitter-leash); this code only tells Zed how to
//! start the language server: `leash lsp`, from the `leash` on the PATH.

use zed_extension_api::{self as zed, LanguageServerId, Result};

struct Leash;

impl zed::Extension for Leash {
    fn new() -> Self {
        Leash
    }

    fn language_server_command(
        &mut self,
        _id: &LanguageServerId,
        worktree: &zed::Worktree,
    ) -> Result<zed::Command> {
        let leash = worktree.which("leash").ok_or_else(|| {
            "`leash` is not on the PATH: install it (https://github.com/Nooticr/leash), then reopen the project"
                .to_string()
        })?;
        Ok(zed::Command {
            command: leash,
            args: vec!["lsp".into()],
            env: worktree.shell_env(),
        })
    }
}

zed::register_extension!(Leash);
