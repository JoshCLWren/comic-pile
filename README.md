# Comic Pile

You have a stack of comics and don't know what to read next. Put your series in Comic Pile, roll the die, and pick up where you left off.

**[Try the demo](https://comic-pile.vercel.app/demo)** · [Open Comic Pile](https://comic-pile.vercel.app) · [Run it locally](#run-it-locally)

[![Comic Pile's Roll screen with a 3D die and a sample queue](docs/images/roll-hero.png)](https://comic-pile.vercel.app/demo)

The demo uses a sample queue. You can roll and try a rating without signing in. Nothing is saved.

## How it works

- **Roll:** Roll the die to pick an eligible issue from your queue. Read it, log a rating, or pass on the pick and roll again.
- **My Comics:** See what's in your stack, check where you left off in a series, or choose what to read without rolling.
- **Reading Lists:** Find a reading order or make your own. Follow a crossover in order while keeping track of the individual issues you've read.
- **History:** See what you've read and how you rated it.

Comic metadata and covers are provided by [ComicVine](https://comicvine.gamespot.com/).

## Run it locally

You'll need Docker with Compose, Node.js, [pnpm](https://pnpm.io/installation) (the repo pins `10.15.0`), and Rust via `rustup`. The repository pins the Rust toolchain in [`rust-toolchain.toml`](rust-toolchain.toml). Python and `uv` are for repository tooling, not the app runtime.

```bash
git clone https://github.com/JoshCLWren/comic-pile.git
cd comic-pile
cp .env.example .env
# Set SECRET_KEY in .env to a long random value (openssl rand -base64 32).
set -a; . ./.env; set +a
export RUST_ROLL_DATABASE_URL="$DATABASE_URL"
export RUST_ROLL_JWT_SECRET="$SECRET_KEY"
make setup
make dev
```

`make setup` starts PostgreSQL on port 5435, installs frontend dependencies, and applies the Rust migrations. It does not require a Neon account. Keep the plain `postgresql://` URL from [`.env.example`](.env.example) for the native API. The database export points the API at the development database, not the template's browser test database. Reload the environment and repeat the exports when opening a new shell.

Open [localhost:5173](http://localhost:5173). Register to start a queue or visit [the local demo](http://localhost:5173/demo). Set `COMICVINE_API_KEY` in the API's environment if you want live ComicVine search and import.

## Stack and docs

The frontend is built with React and Vite. A Rust API built with Axum uses PostgreSQL, and migrations run through the Rust refinery runner. In development, Vite proxies `/api` to the Rust service on port 8010. Production runs on Vercel with Neon PostgreSQL; the deploy workflow applies migrations before releasing the app.

- [Contributing](CONTRIBUTING.md) and [Code of Conduct](CODE_OF_CONDUCT.md)
- [Documentation](docs/README.md) and [architecture](docs/ARCHITECTURE.md)
- [Deployment](docs/DEPLOYMENT.md) and [self-hosting with Neon](docs/DEPLOYMENT.md#self-hosting-with-neon)
- [MIT License](LICENSE)
