#!/bin/sh
# Builds the whole site into _site/, as GitHub Pages serves it:
#   /            the landing page and field guide (site/)
#   /docs/       the book (docs/, mdBook)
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
echo "built _site/"
