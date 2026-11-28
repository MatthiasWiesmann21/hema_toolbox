//! Prints the Argon2 hash for the hema admin password.
//! Usage: build.cmd run -p hema_ui --example hash_password   (then type the password)
//! Set the output as HEMA_ADMIN_HASH when building the release.

fn main() -> anyhow::Result<()> {
    eprint!("Admin password: ");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let pw = line.trim_end_matches(['\r', '\n']);
    anyhow::ensure!(pw.len() >= 10, "use at least 10 characters");
    println!("{}", hema_ui::auth::hash_password(pw)?);
    Ok(())
}
