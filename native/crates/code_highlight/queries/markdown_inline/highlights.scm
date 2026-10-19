; Inline Markdown, coloured as the Electron app's Lezer Markdown styles colour it: links and
; images are link (tok-operator) with their marks processingInstruction (tok-string), as are
; emphasis and code marks and hard breaks. Written for this crate (not upstream).

[
  (inline_link)
  (full_reference_link)
  (collapsed_reference_link)
  (shortcut_link)
  (image)
] @md.link

[
  (emphasis_delimiter)
  (code_span_delimiter)
  (hard_line_break)
] @md.mark

(inline_link ["[" "]" "(" ")"] @md.mark)
(image ["!" "[" "]" "(" ")"] @md.mark)
(shortcut_link ["[" "]"] @md.mark)

(full_reference_link
  (link_label) @md.label)

[
  (uri_autolink)
  (email_autolink)
  (link_destination)
] @md.url

(link_title) @string

[
  (entity_reference)
  (numeric_character_reference)
] @md.entity

(backslash_escape) @md.escape
