# Changes

## Unreleased

- Building a list is linear in memory and fuel: a `var` local's `add` and
  `xs[i] = v` change a list it alone holds in place, and copy a shared one once.
  Scripts that build lists get cheaper, so fuel limits measured on earlier versions
  move.
