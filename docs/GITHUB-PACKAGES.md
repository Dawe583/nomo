# GitHub Packages

`@dawe583/nomo` has not been published yet. To install NOMO today, use the
release command in the [README](../README.md#install). The rest of this page
describes the GitHub Packages path.

The installable NOMO CLI is distributed as `@dawe583/nomo`. Its source remains
the private `@nomo/cli` workspace package. A staging script bundles the CLI,
copies its required assets, and writes the GitHub Packages manifest without
changing workspace package identities.

## Publish

The workflow **Publish NOMO CLI to GitHub Packages** uses `GITHUB_TOKEN` with
`packages: write`. It runs only when manually dispatched from GitHub Actions;
it only publishes from `main`. Publishing a GitHub Release or pushing a tag
does not publish the package.
The package version comes from `packages/cli/package.json`, kept in sync with
the root version by the repository's versioning procedure.

The workflow creates a private package on first publish. If public distribution
is intended, open the package under the `Dawe583` account, go to **Package
settings**, and change its visibility to **Public**. GitHub Packages npm access
still uses authentication, so consumers need a personal access token (classic)
with `read:packages`.

## Install

Add this to the consumer's user or project `.npmrc`:

```ini
@dawe583:registry=https://npm.pkg.github.com
//npm.pkg.github.com/:_authToken=${GH_PACKAGES_TOKEN}
```

Set `GH_PACKAGES_TOKEN` outside the repository, then run:

```sh
npm install --global @dawe583/nomo
nomo --help
```

The repository `.npmrc` maps only the `@dawe583` scope to GitHub Packages. It
contains no credential and leaves unscoped packages on the normal npm registry.

## Edition scope

This package stages the bundled TypeScript CLI only. It carries no Rust
`nomo-tui` payload, so its terminal workspace is JS-only: run
`nomo tui --frontend ts`. Plain `nomo tui` requires a distribution that ships
the native executable and reports a refusal that points at the TypeScript
fallback when it is absent.

See [GitHub's npm registry documentation](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-npm-registry)
for authentication and package visibility details.
