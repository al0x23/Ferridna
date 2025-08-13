Ferridna Artifact Analyzer

A Rust tool for analyzing Foundry-generated contract artifacts (.json files), printing a human-readable summary, and (if possible) deploying the contract into an in-process REVM instance for inspection.

Features
Reads Foundry artifact JSON files (out/<ContractName>.sol/<ContractName>.json).

Displays:

Contract name

Number of ABI entries

Public/external function signatures

Constructor signature (if any)

Creation bytecode length

Deployed bytecode length

Method identifiers (function selectors)

Link references

Deployability check (whether it can be deployed as-is)

Optionally simulates deployment in REVM and reports:

Deployed contract address

Runtime code size

📦 Installation
Make sure you have Rust installed.
Clone the repository and build:

```bash
git clone <repo-url>
cd ferridna
cargo build --release
``` 
🛠 Usage
Compile your contract with Foundry and locate your .json artifact.

```bash
 
 cargo run <your_json_Path>
````

Output example

=== Artifact summary ===
Contract name      : SimpleStorage
ABI entries        : 5
Constructor        : (none)
Functions          : addPerson(string,uint256), listOfPeople(uint256), ...
Bytecode (creation): 4790 hex chars 
DeployedBytecode   : 4726 hex chars 
Bytecode bytes     : 2395 bytes (first 8: 0x6080604052348015)
--- REVM deploy (in-process) ---
Created at         : 0x8f7a45ebde059392e46a46dcc14ab24681a961ea
Runtime code bytes : 2363
Method identifiers : 5 (first up to 5: ...)
Link references    : none
Deployable (as-is) : YES ✅


⚠️ Notes
REVM deployment will be skipped if:

The artifact is missing creation bytecode

Link references are unresolved

Works best with Foundry v0.2+ artifacts.

This tool does not interact with a real blockchain — everything is done locally in memory.
