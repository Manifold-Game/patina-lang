# Changes

## Unreleased

- Building a list is linear in memory and fuel: a `var` local's `add` and
  `xs[i] = v` change a list it alone holds in place, and copy a shared one once.
  Scripts that build lists get cheaper, so fuel limits measured on earlier versions
  move.
- A whole-list read (passing the list to a function, assigning it, `for x in xs`) or
  a `wait` gives that ownership up, and the next change copies once more: a loop that
  both adds to a list and reads all of it every turn still copies every turn.
