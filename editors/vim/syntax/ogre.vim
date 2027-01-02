scriptencoding utf-8

if exists('b:current_syntax')
  finish
endif

" Later rules win where two of them start at the same place, so the general ones come first.
syntax match ogreOperator "[-+*/%^!&|<>=~×⨿≠≥≤∨∧¬不]"
syntax match ogreArrow "[-~]>\|=>\|:=\|≔\|<-\ze\s"
syntax match ogreAction "@"

syntax match ogreCall "\<[a-z_][A-Za-z0-9_]*\ze("
syntax match ogreType "\<[A-Z][A-Za-z0-9_]*\>"
syntax match ogreBuiltin "\<\%([UI]\%(0\|[1-9][0-9]*\)\?\|Unit\|Int\|Nat\|IO\|Lifetime\|Ref\|Bool\)\>"
syntax match ogreKind "\$\+\%([A-Z][A-Za-z0-9_]*\)\?"
syntax match ogreQuantifier "[∀∃]"

syntax match ogreNumber "\<[0-9][0-9_]*\>"
syntax match ogreNumber "\<0[xX][0-9A-Fa-f_]\+\>"
syntax match ogreNumber "\<0[oO][0-7_]\+\>"
syntax match ogreNumber "\<0[bB][01_]\+\>"
syntax match ogreFloat "\<[0-9][0-9_]*\.[0-9][0-9_]*\%([eE][-+]\?[0-9][0-9_]*\)\?\>"
syntax match ogreFloat "\<[0-9][0-9_]*[eE][-+]\?[0-9][0-9_]*\>"
" In `nested.0.1` these are positions.
syntax match ogreNumber "\%([A-Za-z0-9_)]\.\|::\)\@<=[0-9]\+\%(\.[0-9]\+\)*\>"

syntax match ogreConstant "\%(\<const\s\+\)\@<=[a-z_][A-Za-z0-9_]*"

syntax keyword ogreDeclaration const let type class instance
syntax keyword ogreConditional if then else match
syntax keyword ogreStatement ret
syntax keyword ogreKeyword where is claim trust unsafe cardinality bytes bits forall
syntax keyword ogreBoolean true false

syntax match ogreEscape "\\." contained
syntax region ogreString start=+"+ skip=+\\.+ end=+"+ contains=ogreEscape
syntax region ogreCharacter start=+'+ skip=+\\.+ end=+'+ end=+$+ contains=ogreEscape

syntax match ogreComment "#.*$" contains=@Spell
syntax match ogreComment "//.*$" contains=@Spell
syntax region ogreComment start="/\*" end="\*/" contains=ogreComment,@Spell

" Code blocks in documentation. One without a language, or with `ogre` or `error`, is Ogre code.
syntax cluster ogreCode contains=ogreOperator,ogreArrow,ogreAction,ogreCall,ogreType,ogreBuiltin,
      \ogreKind,ogreQuantifier,ogreNumber,ogreFloat,ogreConstant,ogreDeclaration,ogreConditional,
      \ogreStatement,ogreKeyword,ogreBoolean,ogreString,ogreCharacter,ogreComment,ogreDocumentation
syntax match ogreDocumentation "///.*$" contains=@Spell
syntax match ogreDocumentation "/\*\*/"
syntax match ogreMargin "^\s*///" contained
syntax match ogreBlockMargin "^\s*\*/\@!" contained
syntax region ogreText matchgroup=ogreDocumentation start="^\s*///\s*\z(```\+\).*$"
      \ end="^\s*///\s*\z1`*\s*$" end="^\ze\%(\s*///\)\@!"
syntax region ogreExample matchgroup=ogreDocumentation
      \ start="^\s*///\s*\z(```\+\)\s*\%(\%(ogre\|error\)\>[ ,]*\)*$"
      \ end="^\s*///\s*\z1`*\s*$" end="^\ze\%(\s*///\)\@!"
      \ contains=@ogreCode,ogreMargin
" Keep the opening delimiter out of the nested comment rule.
syntax region ogreDocumentation matchgroup=ogreDocumentation start="/\*\*/\@!" end="\*/"
      \ contains=ogreComment,ogreBlockText,ogreBlockExample,@Spell
syntax region ogreBlockText contained matchgroup=ogreDocumentation start="^\s*\*\?\s*\z(```\+\).*$"
      \ end="^\s*\*\?\s*\z1`*\s*$" end="\ze\*/"
syntax region ogreBlockExample contained matchgroup=ogreDocumentation
      \ start="^\s*\*\?\s*\z(```\+\)\s*\%(\%(ogre\|error\)\>[ ,]*\)*$"
      \ end="^\s*\*\?\s*\z1`*\s*$" end="\ze\*/"
      \ contains=@ogreCode,ogreBlockMargin

syntax sync minlines=200

highlight default link ogreOperator Operator
highlight default link ogreArrow Operator
highlight default link ogreAction Special
highlight default link ogreCall Function
highlight default link ogreConstant Function
highlight default link ogreType Type
highlight default link ogreBuiltin Type
highlight default link ogreKind Type
highlight default link ogreQuantifier Keyword
highlight default link ogreNumber Number
highlight default link ogreFloat Float
highlight default link ogreDeclaration Keyword
highlight default link ogreConditional Conditional
highlight default link ogreStatement Statement
highlight default link ogreKeyword Keyword
highlight default link ogreBoolean Boolean
highlight default link ogreEscape SpecialChar
highlight default link ogreString String
highlight default link ogreCharacter Character
highlight default link ogreComment Comment
highlight default link ogreMargin ogreDocumentation
highlight default link ogreBlockMargin ogreDocumentation
highlight default link ogreText ogreDocumentation
highlight default link ogreBlockText ogreDocumentation
highlight default link ogreDocumentation SpecialComment

let b:current_syntax = 'ogre'
