fn main() -> anyhow::Result<()> {
    let agents = acp_client::discover()?;
    for item in &agents {
        println!(
            "{} · CLI {} · ACP {} · login {:?}",
            item.id,
            item.cli.is_some(),
            item.adapter.is_some(),
            acp_client::authenticated(item)
        );
    }
    let registry = acp_client::Registry::load(&acp_client::data_dir()?)?;
    println!("{} agents in the registry", registry.agents.len());
    if let Some(id) = std::env::args().nth(1) {
        let agent = acp_client::resolve(&id)?;
        println!("{} adapter ready", agent.name);
    }
    Ok(())
}
