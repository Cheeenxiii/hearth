# The home service

> **Being built.** The service starts and answers its own commands, and nothing else yet: it cannot be paired with a console, so it keeps no save and offers no game. No version is published: the program is built from this repository.

`hearth-home` is an optional program for a machine of the home that is always on, such as a small board, a NAS or an old computer. It is to keep the saves of every console, with more earlier ones than a console does, and games. Hearth never needs it, and consoles go on without it. It has no account, no web page, and makes no connection to the Internet. [ADR 0085](adr/0085-the-home-service.md) describes all that it will do.

It needs Linux on a 64-bit PC or a 64-bit ARM processor. Nothing else has to be installed for the program itself.

## Build it

With the Rust toolchain, and `musl-gcc` from the package `musl-tools` of Debian and Ubuntu, in this repository:

```sh
target=x86_64-unknown-linux-musl   # on ARM: aarch64-unknown-linux-musl
rustup target add $target
TARGET_CC=musl-gcc cargo build --release --locked --package hearth-home --target $target
```

The program is `target/$target/release/hearth-home`.

## Install it in a container

Make the image. `podman` takes the same commands as `docker`.

```sh
install -D --target-directory=out/home/usr/bin target/$target/release/hearth-home
mkdir --parents out/home/data
docker build --tag hearth-home --file crates/hearth-home/dist/Containerfile out/home
```

Before you give the image to anyone else, `cargo xtask licenses home --destdir out/home` adds the licences of what the program is made of, and the image is made again.

Then start it, with your directory of games in place of `/srv/games`, or without that line:

```sh
docker run --detach --name hearth-home --restart unless-stopped \
    --network host --read-only --cap-drop ALL --security-opt no-new-privileges \
    --cpu-shares 128 \
    --volume hearth-home:/data \
    --volume /srv/games:/games:ro \
    hearth-home
docker exec hearth-home hearth-home status
```

- **`--network host` is needed**: consoles find the service by announcements, which do not enter the network of a container, and the service would take every address for that of the container's router.
- **It does not run as root**, but as the user 65532, to whom a new volume belongs. That user must be able to read the directory of games.
- **To keep the data in a directory of yours**, make it first, then run the container as its owner: `--user "$(id -u):$(id -g)" --volume "$HOME/hearth-home:/data"`. Podman without root also needs `--userns keep-id`.

## Install it with systemd

```sh
sudo install --target-directory=/usr/local/bin target/$target/release/hearth-home
sudo install --mode=0644 --target-directory=/etc/systemd/system crates/hearth-home/dist/hearth-home.service
sudo systemctl daemon-reload
sudo systemctl enable --now hearth-home
sudo hearth-home status
```

It runs under an account that only exists meanwhile, sees no home directory, writes only in `/var/lib/hearth-home`, and leaves the processor and the disk to the rest of the machine first. Its log is in `journalctl --unit hearth-home`.

To change its options, run `sudo systemctl edit hearth-home`, write for example what follows, then `sudo systemctl restart hearth-home`:

```ini
[Service]
Environment=HEARTH_HOME_GAMES=/games
BindReadOnlyPaths=/srv/games:/games
Environment="HEARTH_HOME_NAME=Living room"
```

`BindReadOnlyPaths=` shows the service one directory, even one in a home, which it cannot see otherwise. Its account belongs to nobody, so every account must be able to read the files there.

## Options

`hearth-home serve` takes each as an argument or as an environment variable. `hearth-home status` takes the first one.

| Argument | Variable | What it sets |
|---|---|---|
| `--data` | `HEARTH_HOME_DATA` | The directory where it keeps everything: `/var/lib/hearth-home`, and `/data` in the container |
| `--games` | `HEARTH_HOME_GAMES` | A directory of games: none, and `/games` in the container |
| `--name` | `HEARTH_HOME_NAME` | The name that consoles show: that of the machine |
| `--allow` | `HEARTH_HOME_ALLOW` | More addresses to answer, such as `10.8.0.0/24`: none. Several are separated by commas |
| `--history-limit` | `HEARTH_HOME_HISTORY_LIMIT` | What the earlier saves of all games may take, in K, M, G or T: `20G` |

An empty variable counts as one that is not set.

`RUST_LOG=debug` makes the log longer.

## Which addresses it answers

- the private and link-local ones: `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `169.254.0.0/16`, `fc00::/7`, `fe80::/10`, and those of the machine itself;
- the IPv6 networks that the machine is in, which it looks up again as the router changes them;
- those of `--allow`. A private tunnel may need it: Tailscale, for example, gives addresses in `100.64.0.0/10`.

`hearth-home status` and the log show the last two. These addresses are only a first barrier: the service is to answer no device that is not paired.

**It is made for a machine at home, not for a rented server.** There, the private ranges and the IPv6 network of the machine can hold machines of other customers, and the service cannot tell them from yours. If you run it there all the same, close the machine's firewall to everything but your tunnel.

## The games directory

The service only reads the directory of `--games`: it never changes, renames or deletes anything there. It must be apart from the directory of data, neither inside the other. Games that consoles send are kept in the directory of data.

## Backups

Stop the service first: a copy made while it runs may miss what is being written. Then copy the whole directory of data, and start the service again.

```sh
docker stop hearth-home
docker cp --archive hearth-home:/data hearth-home-backup
docker start hearth-home
```

```sh
sudo systemctl stop hearth-home
sudo cp --archive /var/lib/hearth-home/. hearth-home-backup
sudo systemctl start hearth-home
```

To bring a copy back, stop the service, put the content of the copy in place of that of the directory of data, and start the service. Consoles then give it again the current saves that the copy lacks. Under systemd, `sudo cp --archive hearth-home-backup/. /var/lib/hearth-home` is enough: the files get their account at the start.

## Who can read the saves

The saves are stored as they are, not encrypted. Whoever administers the machine, or gets hold of its disk or of a backup, can read them. The other accounts of the machine cannot: the service makes its directory for its own account alone. One that you made yourself keeps the permissions you gave it.

## Remove it

This deletes the saves and the games that the service keeps. The directory of `--games` stays.

```sh
docker rm --force hearth-home
docker volume rm hearth-home
docker image rm hearth-home
```

```sh
sudo systemctl disable --now hearth-home
sudo systemctl clean --what=state hearth-home
sudo rm --recursive --force /etc/systemd/system/hearth-home.service /etc/systemd/system/hearth-home.service.d
sudo rm /usr/local/bin/hearth-home
sudo systemctl daemon-reload
```
