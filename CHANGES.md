# Changes

## Unreleased

- `xs[i] = v` on a `var` local writes a list it alone holds in place, and copies a
  shared one once. A whole-list read (passing the list to a function, assigning it,
  `for x in xs`) or a `wait` gives that ownership up, and the next write copies once
  more. Scripts that write lists item by item get cheaper, so fuel limits measured on
  earlier versions move.
