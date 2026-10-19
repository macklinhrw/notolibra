/* The 20 built-in applets, mirrored from src/workspace/launcher-applets.ts.
   `touches` is illustrative marketing copy: the plain Markdown each applet reads or writes. */
window.APPLET_CATEGORIES = ['All applets', 'Notes', 'Explore', 'Organize', 'System'];

window.APPLETS = [
  { id: 'new-note', name: 'New note', description: 'Capture a thought with your configured template', category: 'Notes', icon: 'file-plus-2', tone: 'accent', touches: 'Inbox/Untitled.md' },
  { id: 'daily-note', name: 'Daily note', description: 'Open today’s journal', category: 'Notes', icon: 'calendar-days', tone: 'warm', touches: 'Daily/2026-09-28.md' },
  { id: 'drawing', name: 'Drawing', description: 'Sketch on an infinite canvas, saved as Markdown', category: 'Notes', icon: 'pen-line', tone: 'accent', touches: 'Drawings/Sketch.md' },
  { id: 'recent-notes', name: 'Recent notes', description: 'Recently edited or created notes', category: 'Notes', icon: 'clock-3', tone: 'green', touches: 'modified dates' },
  { id: 'search', name: 'Search', description: 'Find notes and text in your vault', category: 'Explore', icon: 'search', tone: 'accent', touches: 'every .md file' },
  { id: 'chat', name: 'Chat', description: 'Think with Codex about your notes and readings', category: 'Explore', icon: 'messages-square', tone: 'green', touches: '@mentioned notes' },
  { id: 'feeds', name: 'Feeds', description: 'Read RSS and Atom feeds, and save articles as notes', category: 'Explore', icon: 'rss', tone: 'warm', touches: 'Clippings/*.md' },
  { id: 'ebooks', name: 'Ebook reader', description: 'Read EPUB books from your vault', category: 'Explore', icon: 'book-open', tone: 'warm', touches: 'Books/*.epub' },
  { id: 'graph', name: 'Vault graph', description: 'Explore connections between notes and tags', category: 'Explore', icon: 'waypoints', tone: 'accent', touches: '[[wiki links]]' },
  { id: 'references', name: 'References', description: 'Most referenced notes and tags', category: 'Explore', icon: 'tags', tone: 'green', touches: '#tags' },
  { id: 'recent-references', name: 'Recent references', description: 'Notes and tags linked recently', category: 'Explore', icon: 'network', tone: 'accent', touches: 'new links' },
  { id: 'bookmarks', name: 'Bookmarks', description: 'Your saved notes and folders', category: 'Explore', icon: 'bookmark', tone: 'warm', touches: 'saved paths' },
  { id: 'recent-history', name: 'Recent history', description: 'Recently opened files', category: 'Explore', icon: 'history', tone: 'green', touches: 'opened files' },
  { id: 'tasks', name: 'Tasks', description: 'Inbox, today, upcoming and projects, kept as Markdown', category: 'Organize', icon: 'list-todo', tone: 'green', touches: '- [ ] checkboxes' },
  { id: 'schedule', name: 'Schedule', description: 'Plan tasks on a day, week or month calendar', category: 'Organize', icon: 'calendar-clock', tone: 'warm', touches: 'task dates' },
  { id: 'pomodoro', name: 'Pomodoro', description: 'Focus in timed sessions with breaks, logged to your daily note', category: 'Organize', icon: 'timer', tone: 'accent', touches: 'Daily/2026-09-28.md' },
  { id: 'files', name: 'Files', description: 'Browse and organize your vault', category: 'Organize', icon: 'files', tone: 'accent', touches: 'folders' },
  { id: 'calendar', name: 'Calendar', description: 'Browse daily and periodic notes', category: 'Organize', icon: 'calendar-days', tone: 'warm', touches: 'periodic notes' },
  { id: 'outline', name: 'Outline', description: 'Navigate headings in the current note', category: 'Organize', icon: 'list-tree', tone: 'green', touches: '# headings' },
  { id: 'settings', name: 'Settings', description: 'Appearance, editing, shortcuts and vault preferences', category: 'System', icon: 'settings-2', tone: 'accent', touches: 'preferences' },
];
