# trash2review — holding pen, not a deletion

Files moved here by the cleanup pipeline are NOT deleted. They were judged
redundant or dead but stay in git history and on disk for human review.

To restore a file:
    git mv trash2review/<mirrored-path> <original-path>

Empty this folder yourself once you've reviewed — the pipeline never will.
