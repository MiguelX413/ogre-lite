set nocompatible
let s:grammar = expand('<sfile>:p:h:h') . '/syntax/ogre.vim'

function! s:check(lines, expected, after)
  enew!
  call setline(1, a:lines)
  unlet! b:current_syntax
  execute 'source ' . fnameescape(s:grammar)
  syntax sync fromstart
  let line = match(a:lines, 'const a') + 1
  let column = match(getline(line), 'const') + 1
  call assert_equal(a:expected, synIDattr(synID(line, column, 1), 'name'), string(a:lines))
  let line = match(a:lines, 'const b') + 1
  let column = match(getline(line), 'const') + 1
  call assert_equal(a:after, synIDattr(synID(line, column, 1), 'name'), string(a:lines))
endfunction

for length in [3, 4, 5]
  let fence = repeat('`', length)
  let shorter = repeat('`', length - 1)
  for ending in [fence, fence . '`']
    for language in ['', 'ogre', 'error', 'text']
      let expected = language ==# 'text' ? 'ogreText' : 'ogreDeclaration'
      call s:check(['/// ' . fence . language, '/// ' . shorter, '/// const a := 1;',
            \ '/// ' . ending, '/// const b := 1;'], expected, 'ogreComment')
      let expected = language ==# 'text' ? 'ogreBlockText' : 'ogreDeclaration'
      call s:check(['/**', ' * ' . fence . language, ' * ' . shorter, ' * const a := 1;',
            \ ' * ' . ending, ' * const b := 1;', ' */'], expected, 'ogreDocumentation')
    endfor
  endfor
endfor

if !empty(v:errors)
  call writefile(v:errors, '/dev/stderr')
  cquit
endif
qa!
