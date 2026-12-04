Add a repository check to this project.

Create `scripts/check_text_files.py`: a Python CLI that validates every text
file under a root directory and reports:

- trailing whitespace on a line,
- CRLF line endings,
- a missing final newline.

The default root is the current directory. Print one `path:line: message` line
per problem to stderr and exit 1; exit 0 when clean. Add `--fix` to rewrite
files (trailing whitespace removed, CRLF converted to LF, final newline added)
and `--root PATH` to choose the directory.

Also create `tests/test_check_text_files.py` covering a clean tree, each
violation, and `--fix`.

Make the change ready to push.
