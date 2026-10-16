fn main() -> anyhow::Result<()> {
    print!("{}", kernel_host::backends::text_metrics_module()?);
    Ok(())
}
