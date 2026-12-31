# Editors

`editors/vscode` has the colours for VS Code and the JetBrains IDEs, and `editors/vim` those for
Vim. They only look at how the code is written, so they work in files with mistakes too.

## VS Code

Run "Developer: Install Extension from Location..." from the command palette and choose
`editors/vscode`.

## IntelliJ IDEA, CLion and other JetBrains IDEs

In the settings, open Editor | TextMate Bundles, click the plus and choose `editors/vscode`. The
TextMate Bundles plugin has to be on, which it is by default.

## Vim

Add the folder to your `vimrc`, before `syntax on`:

```vim
set runtimepath^=/path/to/ogre-lite/editors/vim
filetype plugin on
syntax on
```

## Language server

`ogre lsp` is a language server: an editor starts it and talks to it over standard input and
output. It shows the problems that `ogre check` finds while you type, and formats files like
`ogre fmt`. A file with syntax errors isn't formatted.

## Changing the colours

The grammar is `editors/vscode/syntaxes/ogre.tmLanguage.json`, and the Vim rules are in
`editors/vim/syntax/ogre.vim`. A new keyword has to go in both, which the tests check. Other tokens
aren't checked.
