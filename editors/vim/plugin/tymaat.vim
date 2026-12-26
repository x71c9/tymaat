" tym language server in Vim through vim-lsp
" (https://github.com/prabirshrestha/vim-lsp), when it is installed: go to
" definition of [[...]], hover, references and the errors of tym check.
if exists('g:loaded_tymaat')
  finish
endif
let g:loaded_tymaat = 1

function! s:program() abort
  for l:candidate in ['tym', 'tymaat', '~/.local/bin/tym', '~/.cargo/bin/tym']
    let l:path = expand(l:candidate)
    if executable(l:path)
      return l:path
    endif
  endfor
  return 'tym'
endfunction

function! s:register() abort
  call lsp#register_server({
        \ 'name': 'tymaat',
        \ 'cmd': {server_info -> [s:program(), 'lsp']},
        \ 'root_uri': {server_info -> lsp#utils#path_to_uri(
        \   lsp#utils#find_nearest_parent_file_directory(
        \     lsp#utils#get_buffer_path(), 'tymaat.ini'))},
        \ 'allowlist': ['tymaat'],
        \ })
endfunction

augroup tymaat_lsp
  autocmd!
  autocmd User lsp_setup call s:register()
augroup END
