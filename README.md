# rust-tf2-utilities
A fast, reliable, and easy-to-use Rust library for accessing detailed Team Fortress 2 (TF2) data, including items, skins, effects, and more.

This is the Rust version of [python-tf2-utilities](https://github.com/dixon2004/python-tf2-utilities). Both give the same SKUs and names.

## Key Features
- **Item Management:** Easily convert between item SKUs, names, and objects.
- **Schema Integration:** Look up items, qualities, effects, paints, skins, and crates in the TF2 schema.
- **Steam Inventories:** Convert items from a Steam inventory to SKUs.
- **Automatic Updates:** Keep the schema up to date in the background.

## Installation
Add the library to your `Cargo.toml`:
```toml
[dependencies]
tf2-utilities = "0.1"
serde_json = "1" # Only to read Steam inventories or to save the schema
```

### Prerequisites:
- Rust 1.88 or later
- A Steam Web API key (obtain it from [here](https://steamcommunity.com/dev/apikey))

## Getting Started

### Initialize the Library
To initialize the schema, you’ll need your Steam Web API key:
```rust
use std::time::Duration;
use tf2_utilities::{Tf2, UpdateError};

fn main() -> Result<(), UpdateError> {
    // Update the schema every day
    let day = Duration::from_secs(24 * 60 * 60);
    let tf2 = Tf2::with_auto_update("your_steam_api_key", day)?;
    let schema = tf2.schema();

    println!("{:?}", schema.sku_from_name("Mann Co. Supply Crate Key")); // Some("5021;6")
    Ok(())
}
```

- Use `Tf2::new("your_steam_api_key")` if you don't need automatic updates.
- Keep `tf2` and call `tf2.schema()` each time you need the schema. A schema that you already have does not change, and the updates stop when `tf2` is dropped.
- The interval is at least a minute. If an update fails, the old schema is kept and the error is logged with the [`log`](https://crates.io/crates/log) crate.
- Downloads block the thread. In async code, use something like Tokio's `spawn_blocking`.

### Common Use Cases

- Convert Item SKU to Item Name
```rust
let item_name = schema.name_from_sku("5021;6");
println!("{item_name:?}"); // Some("Mann Co. Supply Crate Key")
```

- Convert Item Name to Item SKU
```rust
let item_sku = schema.sku_from_name("Mann Co. Supply Crate Key");
println!("{item_sku:?}"); // Some("5021;6")
```

- Look Up an Item or Effect
```rust
if let Some(item) = schema.item_by_name("Team Captain") {
    println!("{}", item.defindex); // 378
}
println!("{:?}", schema.effect_name(13)); // Some("Burning Flames")
```

- Save the Schema and Use It Later
```rust
use tf2_utilities::{RawSchema, Schema};

let raw = RawSchema::download("your_steam_api_key")?;
std::fs::write("schema.json", serde_json::to_string(&raw)?)?;

let raw: RawSchema = serde_json::from_str(&std::fs::read_to_string("schema.json")?)?;
let schema = Schema::new(&raw)?;
```

### SKU Utilities

- Convert Item SKU to Item Object
```rust
use tf2_utilities::Item;

let item = Item::from_sku("205;11;kt-3")?;
println!("{}", item.killstreak); // 3
```

- Convert Item Object to Item SKU
```rust
use tf2_utilities::Item;

let item = Item { defindex: 5021, quality: 6, ..Item::default() };
println!("{}", item.to_sku()); // 5021;6
```

- Convert Steam Inventory API Data to Item SKU

`item_from_inventory` reads an item *description* object from the Steam Community inventory
endpoint (e.g. `https://steamcommunity.com/inventory/<steamid>/440/2?l=english`).
```rust
use tf2_utilities::InventoryItem;

// json is one entry from the inventory response's "descriptions" array
let inventory_item: InventoryItem = serde_json::from_str(json)?;
let item_sku = schema.item_from_inventory(&inventory_item)?.to_sku();
```

## Logging
The `trace` level of the `log` crate is turned off for your whole program, because your API key would be in it. Your program can't use another `max_level_` feature of `log`, and must not use `release_max_level_trace`.

## Coming from Python
| Python                                             | Rust                                           |
|----------------------------------------------------|------------------------------------------------|
| `TF2(api_key)`                                     | `Tf2::new`                                     |
| `TF2(api_key, auto_update=True, update_time=...)`  | `Tf2::with_auto_update`                        |
| `lite`                                             | Not needed, only the used fields are kept      |
| `schema.get_sku_from_name`, `get_name_from_sku`    | `schema.sku_from_name`, `name_from_sku`        |
| `schema.get_item_object_from_name`, `get_name`     | `schema.item_from_name`, `name`, `name_with`   |
| `schema.get_item_by_item_name`, `get_item_by_sku`  | `schema.item_by_name`, `item_by_sku`           |
| `schema.fix_item`, `check_existence`               | `schema.fix_item`, `item_exists`               |
| `schema.test_sku`                                  | `is_valid_sku`                                 |
| `schema.to_json`                                   | `RawSchema`, saved with `serde`                |
| `SKU.from_string`                                  | `Item::from_sku`                               |
| `SKU.from_object`                                  | `Item::to_sku`, `Item::to_legacy_sku`          |
| `SKU.from_API`                                     | `schema.item_from_inventory(...)?.to_sku()`    |

A name that can't be read gives `None`, not a SKU with `None` in it.

## Contributing
We welcome contributions! If you’d like to improve the library, fix bugs, or add features, please fork the repository, create a branch, and submit a pull request. For ideas or issues, feel free to open an issue on GitHub.

## License
This project is licensed under the MIT License. See the [LICENSE](LICENSE) file for more details.
