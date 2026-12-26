# Making a release

CI builds and tests a release, and never signs it: the keys belong to the project owner, who also decides when there is one. [ADR 0060](adr/0060-releases-signed-outside-ci.md) says why.

## Once: make the keys

Do this on a computer you trust, in your home directory and never in the repository. Keep a copy of the folder offline: a console accepts nothing signed with another key, so a lost key means installing every console again.

```sh
mkdir -m 0700 ~/hearth-keys ~/hearth-keys/update
gpg --homedir ~/hearth-keys/update --quick-generate-key "Hearth releases" ed25519 sign never
openssl req -x509 -newkey rsa:2048 -days 3650 -subj "/CN=Hearth releases" \
    -keyout ~/hearth-keys/boot-key.pem -out ~/hearth-keys/boot-certificate.pem
```

Both ask for a passphrase. Then propose the public half of the first key, and nothing else, in a pull request. In the repository:

```sh
mkdir -p image/release-key
gpg --homedir ~/hearth-keys/update --export --output image/release-key/update.pgp
```

## Once: let everyone read the sources

The licences of what Hearth contains ask for its sources to be public ([sources.md](sources.md)). GitHub creates their package as private. On the [page of its settings](https://github.com/orgs/hearth-console/packages/container/hearth%2Fsources/settings), under "Danger Zone", change the visibility to public. A release stops until it is.

## Each time

1. **Rehearse.** Start the workflow `release` on `main` with the version, as `1.2.0`, and leave "rehearsal" ticked. It publishes nothing.
2. **Prepare.** Start it again without "rehearsal". It builds the version for both processors, plays the scenarios, publishes the sources, and leaves the files in a draft release.
3. **Sign.** On Linux, in this repository at the commit that the draft names, with systemd 257 or later, cryptsetup, OpenSSL, erofs-utils, mtools, GnuPG and zstd installed:

   ```sh
   gh release download v1.2.0 --dir out/draft
   cargo xtask release sign 1.2.0 out/draft out/signed \
       --boot-key ~/hearth-keys/boot-key.pem \
       --boot-certificate ~/hearth-keys/boot-certificate.pem \
       --update-key ~/hearth-keys/update
   gh release upload v1.2.0 --clobber out/signed/*
   ```

   It asks for the passphrase of the boot key once to check it, then for each signature, and refuses files that do not belong together. If it stops, run it again: `out/draft` is left as it was. Where a tool is not found although it is installed, as `veritysetup` on Debian, add `/usr/sbin` to the `PATH`.

4. **Publish.** Write the notes of the draft on GitHub, keep its link to the sources, then publish it as the latest release. Consoles find it within a day.

A published version is never changed: a mistake is repaired by the next one.
