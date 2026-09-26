# Page tags — version 0.2.29

Tags are another spelling of a page reference. `#Project` and `[[Project]]` resolve to the same Markdown file; `#[[Project planning]]` supports spaces. Properties tags use the same lookup. File paths remain page identities; aliases live in ordinary YAML, not a separate tag registry. Existing files need no migration.

## Opening and completion

A normal click opens a tag page, Command/Ctrl-click or middle click uses existing new-tab behavior, and Alt-click edits text. Both tag and ordinary wiki references contribute to Linked mentions, including tags in Properties. Completion searches every note and known tag reference. Exact and prefix matches precede substring matches; hashtag use ranks otherwise comparable results. The list is virtualized, includes unsaved tags, and matches known aliases. Usage counts reflect notes currently containing the tag, not an independent historical taxonomy.

Missing pages are created only on explicit opening, in the configured inbox, as confirmed by Macklin. Names with slashes or filename punctuation use a readable safe filename plus the original name as an alias. Exclusive creation protects existing files, and filename collisions use a stable suffix. Explicit relative/rooted missing paths and attachment links retain missing-file behavior. Ambiguous pages do not trigger creation.

## Boundaries and efficiency

Page lookup is shared by host navigation, mentions, completion, and rename. It favors the current directory and ancestors for bare names, then unique suffixes and aliases; matching page names has a case-insensitive fallback. Host lookup reuses the current catalog, checks the referenced file, and refreshes metadata for external changes. Tag/alias/reference extraction is cached by file revision; draft extraction is cached by draft identity. Mention groups remain incremental. Rename plans resolve wiki/tag references against one in-memory snapshot, preserve YAML comments/body text, and retain the existing revision checks and rollback protection.

No real vault is modified by tests. Automated coverage includes parsing/exclusions, page ranking, alias and nearby resolution, body/Properties mentions, rename continuity, lazy inbox creation, collision protection, and desktop navigation/completion with a temporary vault and 1,000 suggestions.

Behavior references: [Logseq file-graph Properties documentation](https://github.com/logseq/docs/blob/master/pages/Properties.md) and [Logseq tutorial](https://github.com/logseq/docs/blob/master/pages/tutorial.md). These are behavior references; no Logseq implementation code is imported. This follows the requested file-based page/tag model, not newer Logseq database-specific tag entities.

## Missing-page opening latency — version 0.2.46

The creation response now carries the new document and its parent-folder metadata. The host updates its page resolver and search index directly, and the renderer installs the document in its draft cache before opening the tab. This removes the whole-vault catalog scan and redundant renderer refresh from the click path. Filesystem watching still reconciles changes in the background.

An isolated desktop reproduction with 2,000 substantial notes measured 851 ms from clicking a missing tag to painting its new editor before the fix, and 59 ms afterward. Instrumentation showed that creating the file itself took about 1 ms; a catalog scan alone took 344 ms, followed by another queued refresh. Temporary instrumentation was removed.

The regression harness checks a 300 ms click-to-editor ceiling, inbox content, sidebar visibility, and reuse on a second click. Unit coverage verifies that creation does not read unrelated note contents. Desktop page-tag coverage also checks Properties tags, aliases, completion, and linked mentions. The navigation test's obsolete discard-on-close expectation was updated to verify the existing autosave behavior instead.

Validation: all 159 unit tests and the production build passed. The page-tag desktop suite passed. The packaged 0.2.46 app also measured 59 ms and passed content/sidebar/reuse assertions. The broader tabs/links suite passed its navigation and autosave assertions but timed out on its later active-tab visibility assertion after resizing the window to 900 px; that separate layout check remains unresolved.
