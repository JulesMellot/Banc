//! A server for `cargo xtask idle-bench`: starts with its relay, creates an
//! admin, an admin key and an invitation, prints the invitation link on
//! standard output, then runs until standard input closes.
//!
//! `bench_server <data folder> [<PostgreSQL host:port> [relay-only]]`: with a
//! database the agents open their tunnel, with `relay-only` they get no
//! direct address (docs/measurements.md).
//!
//! `BENCH_ADDRESS` is the address to listen on, 127.0.0.1 by default, and
//! `BENCH_INVITES` the number of links to print, and `BENCH_CACHE_GB` the
//! quota of the cache, for `dev/transfer-bench.sh`.
//!
//! Development tool, not shipped.

use std::io::{BufRead, Write};

use anyhow::Context;
use banc_proto::invite::{Invite, InviteToken};
use banc_proto::keys::{Fingerprint, SecretKey};
use banc_proto::machine::{MachineRole, PersonRole};
use banc_server::config::Config;
use banc_server::{auth, server, state, store};

fn free_port(address: &str) -> anyhow::Result<u16> {
    Ok(std::net::TcpListener::bind((address, 0))?
        .local_addr()?
        .port())
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = args
        .next()
        .context("usage: bench_server <data folder> [<host:port> [relay-only]]")?;
    let collaboration = args.next().map_or(String::new(), |postgres| {
        format!("[collaboration]\npostgres = \"{postgres}\"\n")
    });
    let relay_only = args.next().is_some_and(|word| word == "relay-only");
    let address = std::env::var("BENCH_ADDRESS").unwrap_or_else(|_| "127.0.0.1".to_owned());
    let invites: usize = std::env::var("BENCH_INVITES").map_or(Ok(1), |count| count.parse())?;
    let cache = std::env::var("BENCH_CACHE_GB").map_or(String::new(), |quota| {
        format!("[cache]\nquota_gb = {quota}\n")
    });
    // Nobody outside is asked, unless a measurement is about that.
    let discovery = std::env::var("BENCH_DISCOVERY").unwrap_or_else(|_| "off".to_owned());
    let (relay, iroh) = (free_port(&address)?, free_port(&address)?);
    let public_addrs = if relay_only {
        String::new()
    } else {
        format!("\"{address}:{iroh}\"")
    };
    let text = format!(
        "data_dir = '{dir}'\npublic_url = \"http://localhost:8080\"\n\
         [http]\nlisten = \"{address}:0\"\n\
         [iroh]\naddress_discovery = \"{discovery}\"\nlisten = \"{address}:{iroh}\"\npublic_addrs = [{public_addrs}]\n\
         [relay]\nlisten = \"{address}:{relay}\"\nurl = \"http://localhost:{relay}\"\n\
         {collaboration}{cache}"
    );
    let config = Config::parse(&text, std::path::Path::new("."))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let running = server::start(&config, state::system_clock()).await?;
        let now = running.state.now();
        let admin_key = SecretKey::generate().public();
        let mut links = String::new();
        {
            let mut db = running.state.db();
            let admin = store::create_admin(&db, "bench", "-", now)?.context("admin")?;
            store::set_admin_key(&mut db, &admin_key, admin, now)?;
            for _ in 0..invites {
                let token = InviteToken::from_bytes(auth::random_bytes()?);
                let invite = store::NewInvite {
                    token_hash: &auth::token_hash(token.as_bytes()),
                    user_name: "bench",
                    person_role: PersonRole::Editor,
                    machine_role: MachineRole::Workstation,
                    admin_key: &admin_key,
                    created_by: admin,
                };
                store::create_invite(&db, &invite, now)?;
                let invite = Invite {
                    server: format!("http://{}", running.http_addr),
                    token,
                    fingerprint: Fingerprint::of(&admin_key),
                };
                links.push_str(&invite.link());
                links.push('\n');
            }
        }
        let mut stdout = std::io::stdout();
        stdout.write_all(links.as_bytes())?;
        stdout.flush()?;
        // Runs until the caller closes standard input.
        tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            while std::io::stdin().lock().read_line(&mut line).unwrap_or(0) > 0 {
                line.clear();
            }
        })
        .await?;
        running.shutdown().await
    })
}
