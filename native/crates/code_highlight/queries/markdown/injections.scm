; Inline content goes to the inline grammar and HTML blocks to HTML. A Markdown example's own
; fenced code stays plain, as in the Electron app. The block grammar leaves the inline tokens it
; sees (`*`, `` ` ``, `<`) as children of these nodes; they must go to the injected parser too.

((inline) @injection.content
  (#set! injection.language "markdown_inline")
  (#set! injection.include-children))

((html_block) @injection.content
  (#set! injection.language "html")
  (#set! injection.include-children))
