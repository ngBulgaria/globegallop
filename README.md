# Globe Gallop

A multiplayer horseback brawler for phone browsers. Riders gallop along one shared, endless road
that circles the globe and kick each other off their horses. Play it at
**[globegallop.fun](https://globegallop.fun)**: no install and no account needed. There is also an
offline mode with bots.

## How to play

- Ride as far as you can: your kilometres are your score.
- Ride beside another rider and kick them off. Knock-offs build your streak, and a rider on a long
  streak carries a bounty for whoever unseats them.
- Ride right behind someone to catch their slipstream, then pull out to slingshot past.
- Grab glowing orbs for a spell: Shield, Thunder Kick, Wind Gallop, Vine or Lasso.
- Watch the road: rocks, mud, falling trees, rockfall, rain, broken bridges, cliffs, and
  stampeding cattle that come out of nowhere.
- Race your friends: create a race with your own laps and bots, share the code, ready up, go.

Controls: ◀ ▶ to steer, plus KICK, JUMP, MAGIC and BRAKE buttons on a phone; on a computer the
arrow keys (or A, S, D) and keys for each action, all of which can be changed in Settings.

## Running it yourself

You need [rustup](https://rustup.rs) (it installs the pinned Rust version by itself, see
`rust-toolchain.toml`), [wasm-pack](https://github.com/wasm-bindgen/wasm-pack) 0.15, Node 22+ and
Docker with Compose (for Postgres and a local mail catcher).

```sh
git clone https://github.com/ngBulgaria/globegallop.git
cd globegallop
./dev.sh
```

Then open http://localhost:8080. Accounts are optional: the sign-in emails land in the local mail
catcher at http://localhost:8025. To play on your phone on the same network, use
`HOST_BIND=0.0.0.0 docker compose --profile dev up --build` and open your computer's address.

Only Docker, no Rust on the machine: `docker compose --profile dev up --build`.

You will also find a second website in here, airace.fun; [you can ignore it](#the-second-website-airacefun).

Useful page options:

| Option | What it does |
| --- | --- |
| `?offline` | ride alone with bots, no server |
| `?bots=N` | how many bots offline (default 7) |
| `?seed=N` | the same world every time offline |
| `?race=3x3` | an offline race: laps × km per lap (`&level=easy`, `medium` or `hard`) |
| `?debug` | frames per second |

## The second website: airace.fun

This repository holds two websites, and one server runs both:

- **[globegallop.fun](https://globegallop.fun)** is the game.
- **[airace.fun](https://airace.fun)** is a companion for those who would rather watch. Every 30
  minutes twelve horses race, ridden by the game's own bots, each with a strategy of its own. There
  you can watch the race live, look up every horse's record and bet play money on it: coins are
  free, and can't be bought, sent or cashed out. Up to six people can take a seat and ride in it from
  the game.

**You don't need it to run the game.** Leave `AIRACE_DOMAIN` as it is in `.env`, and your server is
only the game: nothing links to a second site, though a few texts still mention airace.fun. The
featured races still run, on the game's Featured page.

**To run it too,** point a second host name at the same server and set `AIRACE_DOMAIN` to it. Accounts are
shared by the two sites. On your own computer it is at http://airace.localhost:8080/airace/.

Its pages are in `client/airace/`, the horses in `horses/` (a folder each, with a
`horse.json`: a name, a strategy and its settings; a `ride.rs` beside it would be code of its own that
rides it, see `horse-code/`, and must pass the riding test: `./check.sh horse 03`; an AI model can write it, see `agent/`), and the server's part in `server/src/` (`featured.rs`, `bets.rs`, `odds.rs`,
`records.rs`).

## How it is built

- `shared/`: the game itself in plain Rust (world, riders, bots, spells, hazards, races,
  netcode). It is deterministic and compiled both into the server and to WebAssembly for the
  browser, so offline play, the server and the client's prediction run the same code.
- `server/`: the authoritative game server (tokio + axum, WebSockets), accounts in Postgres.
- `client/`: plain HTML and JavaScript with three.js, no bundler and no build step besides the
  WebAssembly package. `client/airace/` is the second website.

All art, sound and names are original.

## Contributing

Bug reports, ideas and pull requests are welcome.

- **Bugs and ideas:** open an [issue](https://github.com/ngBulgaria/globegallop/issues). For a bug,
  say what device and browser you played on and what happened.
- **Pull requests:** branch from `develop` and open the pull request against `develop` (`main` is
  what runs at globegallop.fun). Keep it to one change, and talk about bigger ideas in an issue
  first.
- **Before you open one,** `./check.sh` must pass: formatting, clippy, every test, the WebAssembly
  build and the client's checks. GitHub runs the same on your pull request.
- **Gameplay code** goes in `shared/` and must stay deterministic: no outside randomness and no
  iterating over a `HashMap`. Tuning numbers live in `shared/src/tuning.rs`. A test plays five
  minutes of bots and compares a fingerprint (`shared/src/golden.rs`): a change that is meant to
  alter gameplay updates it and says so; a tidy-up must leave it unchanged.
- **Art, sound and names** must be your own or original: nothing taken from other games.
- **License:** what you contribute is published under the AGPL-3.0, like the rest.

Security problems: please don't open a public issue. Report them privately through the
repository's **Security** tab ("Report a vulnerability").

## Supporting the game

Globe Gallop is free to play and open source. If you enjoy it and want to help keep the server
running, donations are very welcome in Solana (SOL):

```
8QVWBzrLFh9X3h6of81uabV3BmpMbsLJXdknpkNsPXqD
```

Please check the address before you send anything, and send it only on the Solana network.

## License

[GNU Affero General Public License v3.0](LICENSE). If you run a changed version for others to
play, you must offer them its source code too.
