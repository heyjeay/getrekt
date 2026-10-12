//! Could GetRekt know who you are, and who your friends are, from Steam?
//!
//! This runs against app 480 — Spacewar, the test app Valve leaves open to everybody — so it needs
//! no partner account and costs nothing. If it prints your name, your Steam id and your friends
//! list, then the real thing works the same way with a real app id: identity without a login of
//! our own, and a friends list without anybody typing a name at anybody.
//!
//! Needs `steam_api64.dll` beside the exe (any Steam game has one; the official SDK is the place
//! to get it for anything shipped) and Steam running and signed in.
//!
//! Run: `cargo run --release --example steam_probe`

use steamworks::{Client, FriendFlags};

/// Valve's public test app. Standing in for an app id we don't own yet.
const SPACEWAR: u32 = 480;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The SDK reads this from the working directory to know which app it's part of.
    if let Ok(here) = std::env::current_exe() {
        if let Some(dir) = here.parent() {
            let _ = std::fs::write(dir.join("steam_appid.txt"), SPACEWAR.to_string());
            std::env::set_current_dir(dir)?;
        }
    }

    let client = match Client::init_app(SPACEWAR) {
        Ok((client, _pump)) => client,
        Err(e) => {
            println!("Steam didn't answer: {e}");
            println!("\nIs Steam running and signed in? And is steam_api64.dll next to this exe?");
            return Ok(());
        }
    };

    let me = client.user();
    let friends = client.friends();

    println!("== who GetRekt would know you as ==");
    println!("  name:  {}", friends.name());
    println!("  steam: {}", me.steam_id().raw());
    println!("  (no login screen, no name to claim, nothing to type)\n");

    let list = friends.get_friends(FriendFlags::IMMEDIATE);
    println!("== your Steam friends: {} ==", list.len());

    let mut playing = 0;
    for friend in list.iter().take(25) {
        let doing = match friend.game_played() {
            Some(game) => {
                playing += 1;
                format!("in app {}", game.game.app_id().0)
            }
            None => format!("{:?}", friend.state()),
        };
        println!("  {:<28} {:<20} {}", friend.name(), friend.id().raw(), doing);
    }
    if list.len() > 25 {
        println!("  … and {} more", list.len() - 25);
    }

    println!("\n== what this means for the friends panel ==");
    println!("  {playing} of them are in a game right now, which Steam told us without asking them.");
    println!("  With a real app id, the same call says which ones are in GetRekt — so the panel");
    println!("  fills itself in, and nobody has to send anybody a name or a link.");
    Ok(())
}
