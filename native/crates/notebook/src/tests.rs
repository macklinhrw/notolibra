use super::*;
use serde_json::json;

/// A notebook as Jupyter 4.x writes it (nbformat's `writes`).
const WRITTEN: &str = r##"{
 "cells": [
  {
   "cell_type": "markdown",
   "id": "a1b2c3d4",
   "metadata": {},
   "source": [
    "# micrograd exercises\n",
    "\n",
    "1. watch the video — then come back"
   ]
  },
  {
   "cell_type": "code",
   "execution_count": 2,
   "id": "e5f6a7b8",
   "metadata": {
    "collapsed": false
   },
   "outputs": [
    {
     "name": "stdout",
     "output_type": "stream",
     "text": [
      "6.336362190988558\n"
     ]
    },
    {
     "data": {
      "image/png": "iVBORw0KGgo=\n",
      "text/plain": [
       "<Figure size 640x480 with 1 Axes>"
      ]
     },
     "metadata": {},
     "output_type": "display_data"
    },
    {
     "data": {
      "application/json": {
       "a": [
        1,
        2.5,
        1e-05
       ]
      },
      "text/plain": [
       "{'a': 1}"
      ]
     },
     "execution_count": 2,
     "metadata": {},
     "output_type": "execute_result"
    }
   ],
   "source": [
    "from math import sin, cos\n",
    "\n",
    "def f(a, b, c):\n",
    "  return -a**3 + sin(3*b)\n",
    "\n",
    "print(f(2, 3, 4))"
   ]
  },
  {
   "cell_type": "code",
   "execution_count": null,
   "id": "c9d0e1f2",
   "metadata": {},
   "outputs": [],
   "source": []
  }
 ],
 "metadata": {
  "kernelspec": {
   "display_name": "Python 3 (ipykernel)",
   "language": "python",
   "name": "python3"
  },
  "language_info": {
   "name": "python",
   "version": "3.10.13"
  }
 },
 "nbformat": 4,
 "nbformat_minor": 5
}
"##;

#[test]
fn reads_and_writes_back_byte_for_byte() {
    let notebook = Notebook::parse(WRITTEN).unwrap();
    assert_eq!(notebook.cells.len(), 3);
    assert_eq!(notebook.cells[0].kind, CellKind::Markdown);
    assert_eq!(notebook.cells[1].source, "from math import sin, cos\n\ndef f(a, b, c):\n  return -a**3 + sin(3*b)\n\nprint(f(2, 3, 4))");
    assert_eq!(notebook.cells[1].execution_count, Some(2));
    assert_eq!(notebook.cells[1].outputs[0]["text"], json!("6.336362190988558\n"));
    assert_eq!(notebook.cells[1].outputs[1]["data"]["image/png"], json!("iVBORw0KGgo=\n"));
    assert_eq!(notebook.kernel_name(), Some("python3"));
    assert_eq!(notebook.to_json(), WRITTEN);
}

#[test]
fn older_notebooks_keep_having_no_ids_until_upgraded() {
    let old = "{\n \"cells\": [\n  {\n   \"cell_type\": \"code\",\n   \"execution_count\": null,\n   \"metadata\": {},\n   \"outputs\": [],\n   \"source\": [\n    \"x = 1\"\n   ]\n  }\n ],\n \"metadata\": {},\n \"nbformat\": 4,\n \"nbformat_minor\": 2\n}\n";
    let mut notebook = Notebook::parse(old).unwrap();
    assert!(!notebook.cells[0].stored_id);
    assert_eq!(notebook.to_json(), old);
    notebook.ensure_ids();
    let upgraded = notebook.to_json();
    assert!(upgraded.contains("\"nbformat_minor\": 5"));
    assert!(upgraded.contains("\"id\": "));
}

#[test]
fn splits_lines_as_python_does() {
    assert_eq!(split_lines("a\nb\r\nc\rd"), vec!["a\n", "b\r\n", "c\r", "d"]);
    assert_eq!(split_lines("a\n"), vec!["a\n"]);
    assert!(split_lines("").is_empty());
}

#[test]
fn writes_strings_and_numbers_as_python() {
    let value = json!({"b": "tab\tquote\" é \u{1}", "a": [1.0, 1e16, 0.0001, 3]});
    assert_eq!(to_jupyter_json(&value), "{\n \"a\": [\n  1.0,\n  1e+16,\n  0.0001,\n  3\n ],\n \"b\": \"tab\\tquote\\\" é \\u0001\"\n}\n");
}

#[test]
fn streams_join_and_carriage_returns_overwrite() {
    let mut outputs = Vec::new();
    append_output(&mut outputs, json!({"output_type": "stream", "name": "stdout", "text": "loading 10%"}));
    append_output(&mut outputs, json!({"output_type": "stream", "name": "stdout", "text": "\rloading 100%\ndone\n"}));
    append_output(&mut outputs, json!({"output_type": "stream", "name": "stderr", "text": "warn\n"}));
    assert_eq!(outputs.len(), 2);
    assert_eq!(outputs[0]["text"], json!("loading 100%\ndone\n"));
    assert_eq!(overwrite("abc\u{8}d"), "abd");
    assert_eq!(overwrite("x\r\ny"), "x\ny");
}

#[test]
fn merges_edits_to_different_cells() {
    use text_crdt::RecordFormat as _;
    let base = Notebook::parse(WRITTEN).unwrap();
    let mut ours = base.clone();
    ours.cells[0].source = "# micrograd exercises, edited here".into();
    let mut theirs = base.clone();
    theirs.cells[1].outputs.clear();
    theirs.cells[1].execution_count = None;
    let merged = match text_crdt::merge_structured(&NotebookFormat, &base.to_json(), &ours.to_json(), &theirs.to_json()) {
        text_crdt::Structured::Merged(text) => text,
        other => panic!("{other:?}"),
    };
    let merged = Notebook::parse(&merged).unwrap();
    assert_eq!(merged.cells[0].source, "# micrograd exercises, edited here");
    assert!(merged.cells[1].outputs.is_empty());
    assert_eq!(merged.cells[1].execution_count, None);
    assert_eq!(merged.to_json(), {
        let mut expected = base.clone();
        expected.cells[0].source = ours.cells[0].source.clone();
        expected.cells[1].outputs.clear();
        expected.cells[1].execution_count = None;
        expected.to_json()
    });
    // Reading and writing the parts alone changes nothing.
    let parts = NotebookFormat.read(WRITTEN).unwrap();
    assert_eq!(NotebookFormat.write(&parts), WRITTEN);
}

#[test]
fn says_what_is_wrong_with_a_bad_file() {
    assert!(Notebook::parse("{").unwrap_err().contains("valid JSON"));
    assert!(Notebook::parse("{\"nbformat\": 3, \"cells\": []}").unwrap_err().contains("format 3"));
}

#[test]
fn reads_ansi_colours() {
    let runs = ansi_runs("\u{1b}[0;31mValueError\u{1b}[0m: bad \u{1b}[1;38;5;208mx\u{1b}[39m\u{1b}]8;;http://a\u{7}link\u{1b}]8;;\u{7}");
    assert_eq!(runs[0].text, "ValueError");
    assert_eq!(runs[0].style.fg, Some(AnsiColor::Indexed(1)));
    assert_eq!(runs[1].text, ": bad ");
    assert_eq!(runs[1].style, AnsiStyle::default());
    assert_eq!(runs[2].style.fg, Some(AnsiColor::Indexed(208)));
    assert!(runs[2].style.bold);
    assert_eq!(strip_ansi("\u{1b}[31mred\u{1b}[0m and \u{1b}]8;;u\u{7}link\u{1b}]8;;\u{7}"), "red and link");
}

#[test]
fn a_flood_of_stream_output_keeps_its_start_and_end_and_counts_the_rest() {
    let mut outputs = Vec::new();
    for i in 0..20_000 {
        append_output(&mut outputs, json!({"output_type": "stream", "name": "stdout", "text": format!("line {i}\n")}));
    }
    assert_eq!(outputs.len(), 1);
    let text = outputs[0]["text"].as_str().unwrap();
    assert!(text.starts_with("line 0\nline 1\n"));
    assert!(
        text.contains("line 999\n[… 15,000 lines not kept …]\nline 16000\n"),
        "{}",
        &text[text.find("[…").unwrap() - 20..text.find("[…").unwrap() + 60]
    );
    assert!(text.ends_with("line 19999\n"));
    assert_eq!(text.matches('\n').count(), STREAM_HEAD_LINES + STREAM_TAIL_LINES + 1);
    // Progress bars still overwrite their line.
    append_output(&mut outputs, json!({"output_type": "stream", "name": "stdout", "text": "50%"}));
    append_output(&mut outputs, json!({"output_type": "stream", "name": "stdout", "text": "\r100%\n"}));
    assert!(outputs[0]["text"].as_str().unwrap().ends_with("line 19999\n100%\n"));
}

#[test]
fn appending_many_chunks_stays_fast() {
    let start = std::time::Instant::now();
    let mut outputs = Vec::new();
    let chunk = "lots of lines\n".repeat(200);
    for _ in 0..20_000 {
        append_output(&mut outputs, json!({"output_type": "stream", "name": "stdout", "text": chunk.clone()}));
    }
    assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", start.elapsed());
    assert!(outputs[0]["text"].as_str().unwrap().len() <= STREAM_HEAD_BYTES + STREAM_TAIL_BYTES + 64);
}
