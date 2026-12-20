//! A constant table whose rows name a class's constant or an enum's case is stored as its parts,
//! since which declaration `Shade::Dark` reaches is a fact about another file. The settled reading
//! called every such row `array`. Stored for a class's constant too -- keyed by its class and name --
//! and only where the value is parts: a table the syntax settles alone keeps its type.

use expect_test::expect;

use super::check_index;

#[test]
fn a_table_naming_a_case_is_stored_as_its_parts() {
    check_index(
        r#"
//- /src/palette.php
<?php
namespace App;

enum Shade { case Dark; case Light; }

const DEFAULTS = ['wall' => Shade::Light, 7 => 'x', 'y'];

final class Palette
{
    public const BASE = 4;
    private const array ROWS = ['ink' => ['K01', Shade::Dark], 'paper' => ['P02', Shade::Light]];
    private const DOUBLE = self::BASE;
    private const SIZES = ['s' => 1, 'm' => 2];
}
"#,
        expect![[r#"
            state ready
            file src/palette.php [User]
              enum App\Shade @ 4:6-4:11
              class App\Palette @ 8:13-8:20
              constant App\DEFAULTS @ 6:7-6:15
              constant App\DEFAULTS: [wall => \App\Shade::Light, 7 => non-falsy-string, 8 => non-falsy-string]
              constant App\Palette::ROWS: [ink => [0 => non-falsy-string, 1 => \App\Shade::Dark], paper => [0 => non-falsy-string, 1 => \App\Shade::Light]]
              constant App\Palette::DOUBLE: self::BASE
              App\Shade is enum
              App\Shade::case Dark  public  @ 4:19-4:23 (full 4:14-4:24)
              App\Shade::case Light  public  @ 4:30-4:35 (full 4:25-4:36)
              App\Palette is class final
              App\Palette::const BASE  public type from value  @ 10:18-10:22 (full 10:5-10:27)
              App\Palette::const array ROWS  private  @ 11:25-11:29 (full 11:5-11:98)
              App\Palette::const DOUBLE  private  @ 12:19-12:25 (full 12:5-12:39)
              App\Palette::const SIZES  private type from value  @ 13:19-13:24 (full 13:5-13:48)
            catalog
              [class] app\palette -> src/palette.php (App\Palette)
              [class] app\shade -> src/palette.php (App\Shade)
              [const] App\DEFAULTS -> src/palette.php (App\DEFAULTS)
            namespaces
              app -> App x3
            declared keys
            dispatched keys
        "#]],
    );
}

/// A value nested deeper than the cache reads back is not stored: `self::F1 | ... | self::F70` would
/// be written and refused on the next start, turning every warm start cold.
#[test]
fn a_value_deeper_than_the_cache_reads_is_not_stored() {
    let flags: Vec<String> = (1..=70).map(|n| format!("self::F{n}")).collect();
    let fixture = format!(
        "\n//- /src/flags.php\n<?php\nnamespace App;\n\nfinal class Flags\n{{\n    public const F1 = 1;\n    public const ALL = {};\n    public const TWO = self::F1 | self::F1;\n}}\n",
        flags.join(" | ")
    );
    check_index(
        &fixture,
        expect![[r#"
            state ready
            file src/flags.php [User]
              class App\Flags @ 4:13-4:18
              constant App\Flags::TWO: (self::F1 bitwise self::F1)
              App\Flags is class final
              App\Flags::const F1  public type from value  @ 6:18-6:20 (full 6:5-6:25)
              App\Flags::const ALL  public  @ 7:18-7:21 (full 7:5-7:853)
              App\Flags::const TWO  public  @ 8:18-8:21 (full 8:5-8:44)
            catalog
              [class] app\flags -> src/flags.php (App\Flags)
            namespaces
              app -> App x1
            declared keys
            dispatched keys
        "#]],
    );
}
