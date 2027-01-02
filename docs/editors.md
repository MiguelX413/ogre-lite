# Editors

The colours are in `editors/vscode`, for VS Code and the JetBrains IDEs, and `editors/vim`. They
only look at how the code is written, so they work in files with mistakes too. That includes the
examples in [documentation comments](lite-syntax-design.md#documentation-comments).
Documentation uses the editor's documentation-comment style; code inside examples keeps its
usual colours. The appearance follows your colour scheme.

Types, errors and renaming come from the [language server](#language-server), which is part of the
`ogre` command. To install or update it:

```sh
cargo install --locked --path ogre
```

This puts `ogre` in `~/.cargo/bin`. An editor started from a menu may not look there, and then needs
the full path.

## VS Code

The extension needs npm to download a library for the server:

```sh
cd editors/vscode
npm ci
```

Then run "Developer: Install Extension from Location..." from the command palette and choose
`editors/vscode`. If it can't find `ogre`, put the full path in the setting `ogre.server.path`. After
an update, run "Ogre: Restart Language Server". The setting `ogre.server.arguments` can have
[levels for warnings](type-checking.md#warnings).

## IntelliJ IDEA, CLion and other JetBrains IDEs

For colours, open Editor | TextMate Bundles in the settings, click the plus and choose
`editors/vscode`. The TextMate Bundles plugin has to be on, which it is by default.

The server needs version 2026.3 or later and the plugin
[LSP Connection Manager](https://plugins.jetbrains.com/plugin/34030-lsp-connection-manager).
IntelliJ IDEA comes with it, but CLion may not. In the settings, open
Languages & Frameworks | Language Servers, add a server and fill in:

| Field | Value |
| --- | --- |
| Name | `Ogre` |
| Executable path | The full path of `ogre` |
| Arguments | `lsp`, instead of `--stdio` |
| File name patterns | `*.ogre` |

Every project needs this again.

## Vim

Add the folder to your `vimrc`, before `syntax on`:

```vim
set runtimepath^=/path/to/ogre-lite/editors/vim
filetype plugin on
syntax on
```

Vim needs a plugin to use a language server. With [lsp](https://github.com/yegappan/lsp), add this
after the lines above:

```vim
packadd lsp
call LspAddServer([#{name: 'ogre', filetype: ['ogre'], path: '/path/to/ogre', args: ['lsp']}])
call LspOptionsSet(#{showInlayHints: v:true})
```

Its commands include `:LspHover`, `:LspGotoDefinition`, `:LspRename` and `:LspFormat`.

From the repository root, run the Vim grammar tests with:

```sh
vim -Nu NONE -n -es -S editors/vim/tests/documentation.vim
```

## Language server

Editors start `ogre lsp` and talk to it over standard input and output. It gives them:

- The problems that `ogre check` finds, including documentation examples, while you type. `ogre lsp`
  takes the same [`--lint` options](type-checking.md#warnings).
- Formatting, in the style of `ogre fmt`. A file with syntax errors isn't formatted.
- The type of the name under the mouse, including inside documentation examples, and its
  [documentation](lite-syntax-design.md#documentation-comments).
- Where a name is defined, and everywhere it is used. This includes the parts of a type, such as
  `x` in `point.x`. The standard file can't be opened yet.
- Renaming, which is refused if another name would change its meaning. The names of parts can't be
  renamed yet, because types with equal parts are the same type.
- An outline of the file.
- Colours that tell functions, arguments, types, classes and cases apart.
- The types of constants, arguments and `let` names, where the code doesn't state them.

## Changing the colours

The grammar is `editors/vscode/syntaxes/ogre.tmLanguage.json`, and the Vim rules are in
`editors/vim/syntax/ogre.vim`. A new keyword has to go in both. The tests check keyword coverage,
documentation scopes, and opening/closing bracket scopes.

Documentation also has the `comment.documentation.ogre` scope, which JetBrains maps to its
Documentation comment setting. The existing line/block documentation scopes remain available
for VS Code themes. In Vim, `ogreDocumentation` links to `SpecialComment`.

The TextMate grammar gives `()`, `[]`, and `{}` separate opening and closing scopes, including
inside documentation examples. Rainbow Brackets also needs a compatible JetBrains brace-pair
provider; adding TextMate scopes does not supply that integration.
