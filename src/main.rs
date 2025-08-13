use alloy_primitives::{Address, Bytes, U256};
use anyhow::{Context, Result, anyhow};
use revm::{
    Evm,
    db::{CacheDB, EmptyDB},
    primitives::{AccountInfo, Env, ExecutionResult, KECCAK_EMPTY, TransactTo},
};
use serde_json::{Map, Value};
use std::{env, fs, path::Path, process};

fn run() -> Result<()> {
    // 1) take the JSON path from CLI
    let mut args = env::args().skip(1);
    let artifact_path = args
        .next()
        .context("Usage: ferridna <path_to_foundry_artifact.json>")?;

    // 2) read and parse
    let txt = fs::read_to_string(&artifact_path)
        .with_context(|| format!("Failed to read file: {}", artifact_path))?;
    let v: Value =
        serde_json::from_str(&txt).with_context(|| format!("Invalid JSON: {}", artifact_path))?;

    // 3) try to name the contract
    let contract_name = v
        .get("contractName")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            Path::new(&artifact_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "UnknownContract".to_string());

    // 4) ABI
    let abi = v
        .get("abi")
        .ok_or_else(|| anyhow!("Missing 'abi' field in artifact"))?;

    // 5) bytecode.object / deployedBytecode.object
    let bytecode_hex = v
        .pointer("/bytecode/object")
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .trim_start_matches("0x")
        .to_string();

    let deployed_hex = v
        .pointer("/deployedBytecode/object")
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .trim_start_matches("0x")
        .to_string();

    // 6) methodIdentifiers (function => selector)
    let method_ids: Option<Map<String, Value>> = v
        .get("methodIdentifiers")
        .and_then(|x| x.as_object())
        .cloned();

    // 7) linkReferences: link libraries before deployment
    let link_refs = v.pointer("/bytecode/linkReferences").cloned();

    // 8) Constructor
    let constructor_sig = abi_constructor_signature(abi);

    // 9) external/public functions with signature
    let functions = abi_function_signatures(abi);

    let has_bytecode = !bytecode_hex.is_empty();
    let needs_linking = link_refs
        .as_ref()
        .map(|lr| !is_empty_linkrefs(lr))
        .unwrap_or(false);
    let deployable = has_bytecode && !needs_linking;

    // 11) print summary
    println!("=== Artifact summary ===");
    println!("Contract name      : {}", contract_name);
    println!(
        "ABI entries        : {}",
        abi.as_array().map(|a| a.len()).unwrap_or(0)
    );
    match &constructor_sig {
        Some(sig) => println!("Constructor        : {}", sig),
        None => println!("Constructor        : (none)"),
    }
    println!(
        "Functions          : {}",
        if functions.is_empty() {
            "(none)".to_string()
        } else {
            functions.join(", ")
        }
    );

    println!(
        "Bytecode (creation): {} hex chars {}",
        bytecode_hex.len(),
        if has_bytecode { "" } else { "(missing)" }
    );
    println!(
        "DeployedBytecode   : {} hex chars {}",
        deployed_hex.len(),
        if deployed_hex.is_empty() {
            "(missing)"
        } else {
            ""
        }
    );

    // check bytecode is not empty
    if !bytecode_hex.is_empty() {
        // Convert hex (senza "0x") -> Vec<u8>
        let bytecode_bytes = hex::decode(&bytecode_hex).with_context(|| {
            format!(
                "Bytecode is not valid hex (len={}): first 16 = {:?}",
                bytecode_hex.len(),
                &bytecode_hex.chars().take(16).collect::<String>()
            )
        })?;

        // print first 8 bytes to check
        let preview_len = bytecode_bytes.len().min(8);
        println!(
            "Bytecode bytes     : {} bytes (first {}: 0x{})",
            bytecode_bytes.len(),
            preview_len,
            if preview_len > 0 {
                hex::encode(&bytecode_bytes[..preview_len])
            } else {
                "empty".to_string()
            }
        );

        // deployment if bytecode !empty
        if deployable && !bytecode_bytes.is_empty() {
            println!("--- REVM deploy (in-process) ---");
            match deploy_in_revm(bytecode_bytes) {
                Ok((addr, runtime_len)) => {
                    println!("Created at         : 0x{}", hex::encode(addr));
                    println!("Runtime code bytes : {}", runtime_len);
                }
                Err(e) => {
                    println!("Deploy error       : {:#}", e);
                }
            }
        } else {
            println!("Skipping deploy (artifact not deployable as-is or empty bytecode).");
        }
    } else {
        println!("Bytecode bytes     : 0 bytes (empty)");
        println!("Skipping deploy (no bytecode available).");
    }

    // some methodIdentifiers
    if let Some(map) = &method_ids {
        let count = map.len();
        let preview = map
            .iter()
            .take(5)
            .map(|(k, v)| format!("{} -> {}", k, v.as_str().unwrap_or("?")))
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "Method identifiers : {} (first up to 5: {})",
            count, preview
        );
    } else {
        println!("Method identifiers : (missing)");
    }

    // link references
    if needs_linking {
        println!("Link references    : present (libraries must be linked before deploy)");
    } else {
        println!("Link references    : none");
    }

    println!(
        "Deployable (as-is) : {}",
        if deployable { "YES ✅" } else { "NO ❌" }
    );

    Ok(())
}

/// return constructor signature
fn abi_constructor_signature(abi: &Value) -> Option<String> {
    let items = abi.as_array()?;
    for item in items {
        if item.get("type")?.as_str()? == "constructor" {
            // inputs è un array di {name, type, internalType}
            let inputs = item
                .get("inputs")
                .and_then(|x| x.as_array())
                .cloned()
                .unwrap_or_default();
            let types = inputs
                .into_iter()
                .filter_map(|inp| {
                    inp.get("type")
                        .and_then(|t| t.as_str())
                        .map(|s| s.to_string())
                })
                .collect::<Vec<_>>()
                .join(",");
            return Some(format!("constructor({})", types));
        }
    }
    None
}

/// extract signatures of the public/external functions
fn abi_function_signatures(abi: &Value) -> Vec<String> {
    let mut sigs = Vec::new();
    if let Some(items) = abi.as_array() {
        for item in items {
            if item.get("type").and_then(|t| t.as_str()) == Some("function") {
                let name = item
                    .get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("(unnamed)");
                let inputs = item
                    .get("inputs")
                    .and_then(|x| x.as_array())
                    .cloned()
                    .unwrap_or_default();
                let types = inputs
                    .into_iter()
                    .filter_map(|inp| {
                        inp.get("type")
                            .and_then(|t| t.as_str())
                            .map(|s| s.to_string())
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                sigs.push(format!("{}({})", name, types));
            }
        }
    }
    sigs
}

/// true if LinkReferences is empty
fn is_empty_linkrefs(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Object(m) => m.is_empty(),
        Value::Array(a) => a.is_empty(),
        _ => false,
    }
}

/// Deploya un contratto dentro REVM usando il creation bytecode. deployment in REVM using creation bytecode, return the address and the runtime code length

fn deploy_in_revm(bytecode_bytes: Vec<u8>) -> Result<(Address, usize)> {
    // other check
    if bytecode_bytes.is_empty() {
        return Err(anyhow!("Cannot deploy: bytecode is empty"));
    }

    // 1) DB in empty memory
    let mut db = CacheDB::new(EmptyDB::default());

    // 2) fake caller and deal
    let caller = Address::from([0x11u8; 20]);
    // CORREZIONE: Usa MAX per alloy-primitives U256
    let big_balance = U256::from(1_000_000_000_000_000_000_000_000u128); // 1e24 wei

    db.insert_account_info(
        caller,
        AccountInfo {
            balance: big_balance,
            nonce: 0,
            code: None,
            code_hash: KECCAK_EMPTY,
        },
    );

    // 3) preparing execution contest
    let mut env = Env::default();
    // creation contract Tx
    env.tx.caller = caller;
    env.tx.transact_to = TransactTo::Create;
    env.tx.value = U256::ZERO;
    env.tx.gas_limit = 30_000_000; // gas abbondante
    env.tx.data = Bytes::from(bytecode_bytes);

    // 4) tx executed in the evm
    let mut evm = Evm::builder().with_db(db).with_env(Box::new(env)).build();

    let result = evm
        .transact()
        .map_err(|e| anyhow!("Transaction failed: {:?}", e))?;

    // check the result
    match result.result {
        ExecutionResult::Success { output, .. } => {
            // using the nonce to create the address
            let created = caller.create(0); // nonce = 0 for first transaction

            // check non empty state
            let runtime_len = result
                .state
                .get(&created)
                .and_then(|acc| acc.info.code.as_ref())
                .map(|code| code.len())
                .unwrap_or(0);

            Ok((created, runtime_len))
        }
        ExecutionResult::Revert { gas_used, output } => Err(anyhow!(
            "Deploy reverted: gas used {}, output: 0x{}",
            gas_used,
            hex::encode(output)
        )),
        ExecutionResult::Halt { reason, gas_used } => Err(anyhow!(
            "Deploy halted: reason {:?}, gas used {}",
            reason,
            gas_used
        )),
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("Error: {:#}", e);
        process::exit(1);
    }
}
