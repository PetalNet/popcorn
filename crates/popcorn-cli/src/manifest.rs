use anyhow::{Context, Result};
use popcorn_pqc::{MlDsa65KeyPair, MlDsa65PublicKey, SignedReleaseManifest};
use std::{fs, path::PathBuf};
use zeroize::Zeroizing;

#[derive(clap::Subcommand)]
pub enum Manifest {
    Sign {
        #[arg(long = "in")]
        input: PathBuf,
        /// Dedicated ML-DSA-65 release seed (32 bytes or 64 hex digits)
        #[arg(long)]
        key: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    Verify {
        #[arg(long = "in")]
        input: PathBuf,
        #[arg(long)]
        pubkey: String,
    },
}
pub fn run(command: Manifest) -> Result<()> {
    match command {
        Manifest::Sign { input, key, out } => {
            let raw = Zeroizing::new(fs::read(key)?);
            let mut seed = Zeroizing::new([0u8; 32]);
            if raw.len() == 32 {
                seed.copy_from_slice(&raw)
            } else {
                hex::decode_to_slice(raw.trim_ascii(), seed.as_mut())
                    .context("expected release seed")?;
            }
            let key = MlDsa65KeyPair::from_seed(&seed);
            let body = serde_json::from_slice(&fs::read(input)?)?;
            let signed = SignedReleaseManifest::sign(body, &key)?;
            crate::config::save_new(&out, &serde_json::to_vec_pretty(&signed)?)?;
            println!("{}", hex::encode(key.public.0));
        }
        Manifest::Verify { input, pubkey } => {
            let mut key = [0u8; 1952];
            hex::decode_to_slice(pubkey, &mut key)?;
            let signed: SignedReleaseManifest = serde_json::from_slice(&fs::read(input)?)?;
            signed.verify(&[MlDsa65PublicKey(key)])?;
            println!("Verified {}", signed.body.version);
        }
    }
    Ok(())
}
