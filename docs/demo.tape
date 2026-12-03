# Hero recording for the README and the site. Run from the repo root after
# `cargo build --release`:  vhs docs/demo.tape
# Screenshots (docs/assets/shot-*.png) use the same settings plus `Screenshot`.
# The site's video is the gif from just after the document opens (3.0 s in
# the 0.16 recording; check the frames, it moves when the tape changes):
#   ffmpeg -ss 3.0 -i docs/assets/demo.gif -c:v libx264 -preset slow -crf 24 \
#     -pix_fmt yuv420p -movflags +faststart -an docs/assets/demo.mp4
# Its poster, docs/assets/shot-reader.png, is the video's first frame:
#   ffmpeg -i docs/assets/demo.mp4 -frames:v 1 docs/assets/shot-reader.png
# (from the gif at the same time, for a lossless one).
Output docs/assets/demo.gif

Set Shell "bash"
Set FontFamily "Geist Mono"
Set FontSize 15
Set Width 1200
Set Height 720
Set Padding 20
Set Framerate 20
Set Theme "Catppuccin Mocha"
Set TypingSpeed 60ms

# This build, and a throwaway config: the real one is left alone, and the
# "what's new" notice stays out of the recording.
Hide
Type@10ms `export PATH=$PWD/target/release:$PATH XDG_CONFIG_HOME=$(mktemp -d) PS1='$ '`
Enter
Type@10ms `mkdir $XDG_CONFIG_HOME/ink && printf '[behavior]\nupdate_notice = false\n' > $XDG_CONFIG_HOME/ink/config.toml`
Enter
Type "cd docs/assets && clear"
Enter
Sleep 500ms
Show

Sleep 400ms
Type "ink --theme catppuccin showcase.md"
Sleep 300ms
Enter
Sleep 2s

# Scroll down to the display math
Down 8
Sleep 300ms
Down 8
Sleep 1.4s

# Table of contents
Type "t"
Sleep 1.8s
Type "t"
Sleep 600ms

# Search
Type "/"
Sleep 300ms
Type "rollout"
Sleep 400ms
Enter
Sleep 1.8s

# Theme picker: up through the VS Code and GitHub themes, ending on `github`
Type "T"
Sleep 900ms
Up@250ms 6
Sleep 1.8s
Escape
Sleep 1s

Type "q"
Sleep 500ms
