" tymaat: the .ty files of a specification.
autocmd BufNewFile,BufRead *.ty set filetype=tymaat
autocmd FileType tymaat setlocal commentstring=;\ %s
