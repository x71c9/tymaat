" Colors of the .ty files of tymaat, for Vim without a language server.
if exists("b:current_syntax")
  finish
endif

syntax match tymaatNumber /\<\d\+\([.,]\d\+\)\=\>/
syntax match tymaatConstant /\<[A-Z][A-Z0-9_]\+\>/
syntax match tymaatCode /`[^`]\+`/
syntax match tymaatListMark /^\s*\([*+-]\|\d\+[.)]\)\ze\s/
syntax match tymaatLabel /^\s*[[:alnum:]_-]\+:\ze\(\s\|$\)/
syntax match tymaatReference /\[\[[[:alnum:]._-]\+\]\]/
syntax match tymaatTitle /^\[[[:alnum:]._-]\+\]\s*$/
syntax match tymaatPart /^---\(\s.*\)\=$/
syntax match tymaatComment /^;.*$/

highlight default link tymaatTitle Function
highlight default link tymaatReference Function
highlight default link tymaatPart Keyword
highlight default link tymaatListMark Operator
highlight default link tymaatNumber Number
highlight default link tymaatConstant Constant
highlight default link tymaatLabel Identifier
highlight default link tymaatCode String
highlight default link tymaatComment Comment

let b:current_syntax = "tymaat"
