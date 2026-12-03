# Screenshots for the site that aren't in demo.tape. Run from the repo root
# after `cargo build --release`:  vhs docs/shots.tape
# Same settings as demo.tape so every shot on the page matches.
Output target/shots.gif

Set Shell "bash"
Set FontFamily "Geist Mono"
Set FontSize 15
Set Width 1200
Set Height 720
Set Padding 20
Set Framerate 20
Set Theme "Catppuccin Mocha"

# This build, and a throwaway config: the real one is left alone (the theme
# picker saves its choice), and the "what's new" notice stays out of the shots.
Hide
Type@10ms `export PATH=$PWD/target/release:$PATH XDG_CONFIG_HOME=$(mktemp -d) PS1='$ '`
Enter
Type@10ms `mkdir $XDG_CONFIG_HOME/ink && printf '[behavior]\nupdate_notice = false\n' > $XDG_CONFIG_HOME/ink/config.toml`
Enter
Type "cd docs/assets && clear"
Enter
Sleep 500ms
Type "ink --theme catppuccin diagrams.md"
Enter
Sleep 2s
Show

Sleep 500ms
Screenshot docs/assets/shot-diagrams.png
Sleep 200ms
Hide
Type "q"
Sleep 500ms

# The theme picker over the showcase, previewing vscode-dark.
Type "clear && ink --theme catppuccin showcase.md"
Enter
Sleep 2s
Type "/rollout"
Enter
Sleep 500ms
Escape
Type "T"
Sleep 500ms
Up 3
Sleep 1s
Show

Sleep 500ms
Screenshot docs/assets/shot-themes.png
Sleep 200ms
Hide
Escape
Type "q"
