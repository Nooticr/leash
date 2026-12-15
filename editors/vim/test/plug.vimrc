" vim-plug, with the plugin installed as README.md shows it (from a local
" clone here: $LEASH_TEST_REPO, instead of 'Nooticr/leash').
set nocompatible
execute 'source ' . fnameescape($LEASH_TEST_PLUG)
call plug#begin($LEASH_TEST_DIR . '/plugged')
Plug $LEASH_TEST_REPO, { 'rtp': 'editors/vim' }
call plug#end()
