//! Account service benchmarks. Run with `cargo make bench`; reports are in
//! target/criterion/.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use time::macros::datetime;
use wyrmwire_account_service::accounts::{Accounts, LoggedIn};
use wyrmwire_account_service::clock::ManualClock;
use wyrmwire_account_service::hash::Hasher;
use wyrmwire_account_service::store::{AccountId, InMemoryStore};
use wyrmwire_account_service::tickets::TicketIssuer;
use wyrmwire_protocol::check_ticket;

fn tickets(c: &mut Criterion) {
    let issuer = TicketIssuer::new([5; 32]);
    let account = LoggedIn {
        id: AccountId(42),
        username: "Apollo".to_owned(),
    };
    let now = datetime!(2026-12-03 12:00 UTC);
    c.bench_function("tickets/issue", |b| {
        b.iter(|| black_box(issuer.issue(&account, [1; 32], [2; 32], now)));
    });
    // What a world server spends on each join.
    let ticket = issuer.issue(&account, [1; 32], [2; 32], now);
    let service_key = issuer.public_key();
    let seconds = now.unix_timestamp() as u64;
    c.bench_function("tickets/check", |b| {
        b.iter(|| {
            black_box(check_ticket(&ticket, &service_key, &[2; 32], &[1; 32], seconds).unwrap())
        });
    });
}

/// A login at the production Argon2 cost: how much of a core each login
/// takes on the blocking pool.
fn login(c: &mut Criterion) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let accounts = Accounts::new(
        InMemoryStore::default(),
        ManualClock::new(datetime!(2026-12-03 12:00 UTC)),
        Hasher::default(),
    );
    runtime
        .block_on(accounts.sign_up("Apollo", "dragon fire", [1; 32]))
        .unwrap();
    let mut group = c.benchmark_group("accounts");
    group.sample_size(10);
    group.bench_function("login", |b| {
        b.iter(|| {
            black_box(
                runtime
                    .block_on(accounts.log_in("Apollo", "dragon fire", [1; 32]))
                    .unwrap(),
            )
        });
    });
    group.finish();
}

criterion_group!(benches, tickets, login);
criterion_main!(benches);
