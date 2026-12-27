# Arch package

`PKGBUILD` builds the current `main`. It is not in the AUR yet, so build it from this directory:

```sh
makepkg -si
daemond-download-models
ollama pull qwen3.5:4b
systemctl --user enable --now daemond
```

Do not combine it with `scripts/install.sh`. The files in your home directory take precedence over the ones from the package.
