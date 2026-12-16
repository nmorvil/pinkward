# Vendored packages

Effect UI (`@effect/ui`, `@effect/ui-kit`) is not published on npm yet: upstream publishes snapshots of each commit on
[pkg.pr.new](https://pkg.pr.new/~/Effect-TS/ui). Pinkward keeps the snapshot it is built and tested with here, so
that a build never depends on a snapshot still being online.

| File | Package | Upstream commit |
| --- | --- | --- |
| `effect-ui-87a704b.tgz` | `@effect/ui` | [`87a704b`](https://github.com/Effect-TS/ui/commit/87a704b) |
| `effect-ui-kit-87a704b.tgz` | `@effect/ui-kit` | [`87a704b`](https://github.com/Effect-TS/ui/commit/87a704b) |

Both are MIT licensed (`package/LICENSE` inside each archive).

To move to another commit `<sha>`:

```sh
curl -L -o vendor/effect-ui-<sha>.tgz     https://pkg.pr.new/Effect-TS/ui/@effect/ui@<sha>
curl -L -o vendor/effect-ui-kit-<sha>.tgz https://pkg.pr.new/Effect-TS/ui/@effect/ui-kit@<sha>
# point package.json at the new files, delete the old ones, then:
npm install && npm run build && npm run e2e
```

Once Effect UI is on npm, replace both entries of `package.json` with the published versions and delete this folder.
