; Markdown blocks, coloured as the Electron app's Lezer Markdown styles colour them (CommonMark):
; marks are processingInstruction (tok-string), code info and link labels labelName
; (tok-function), URLs url (tok-operator), titles string, escapes escape (tok-operator).
; Heading text, emphasis, code and tables stay plain. Written for this crate (not upstream).

[
  (atx_h1_marker)
  (atx_h2_marker)
  (atx_h3_marker)
  (atx_h4_marker)
  (atx_h5_marker)
  (atx_h6_marker)
  (setext_h1_underline)
  (setext_h2_underline)
  (list_marker_plus)
  (list_marker_minus)
  (list_marker_star)
  (list_marker_dot)
  (list_marker_parenthesis)
  (block_quote_marker)
  (block_continuation)
  (fenced_code_block_delimiter)
] @md.mark

(info_string) @md.label

(link_reference_definition
  (link_label) @md.label)

(link_destination) @md.url

(link_title) @string

(backslash_escape) @md.escape
