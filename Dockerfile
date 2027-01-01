FROM node:24-slim
LABEL org.opencontainers.image.source="https://github.com/Dawe583/nomo"
WORKDIR /void
RUN corepack enable && corepack prepare pnpm@10.33.0 --activate
# The whole workspace goes in before the install: the preinstall guard is a
# script in the tree, and a hand-written list of package manifests goes stale
# each time a package is added. .dockerignore keeps local state out.
COPY . .
RUN pnpm install --frozen-lockfile
CMD ["node", "packages/cli/bin/nomo.mjs", "--help"]
