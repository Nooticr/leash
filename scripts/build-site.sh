#!/bin/sh
# Builds the whole site into _site/, as GitHub Pages serves it:
#   /            the landing page (site/)
#   /book/ /std/ the book, read from docs/src/SUMMARY.md and rendered into the
#                site's layout by site/src/build.py; /md/ holds each page's Markdown
#   /docs/       the same book built by mdBook, the printable version
#   /install.sh  /install.ps1  the installers
# Needs python3, pandoc and mdbook on the PATH.
set -eu
cd "$(dirname "$0")/.."
python3 docs/sync-spec.py
mdbook build docs
python3 docs/check-links.py docs/book .
python3 site/src/build.py
rm -rf _site
mkdir -p _site/docs
cp -r site/. _site/
rm -rf _site/src
cp -r docs/book/. _site/docs/
cp install.sh install.ps1 _site/
touch _site/.nojekyll
python3 docs/check-links.py _site .
echo "built _site/"
