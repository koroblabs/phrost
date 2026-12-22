//! `imports_after`: the `use` lines a project-wide change leaves nothing for.

use expect_test::expect;

use super::{
    changing_a_signature::{changed_by, on_a_parameter},
    inlining_a_method::check,
};

#[test]
fn an_import_goes_with_the_last_code_that_used_it() {
    check(
        r#"
//- /src/Clock.php
<?php
namespace App\Time;

class Clock { public static function now(): int { return 1; } }
class Zone {}
class Span {}
//- /src/Order.php
<?php
namespace App;

use App\Time\Clock;
use App\Time\Span;
use App\Time\Zone;
use App\Unused\Before;

class Order
{
    /**
     * @param Span|null $span
     */
    public static function @at@age(?Zone $zone = null, $span = null): int
    {
        return Clock::now();
    }

    public function text(): Zone { return new Zone(); }
}
//- /src/Page.php
<?php
namespace App\Web;

use App\Order;

class Page
{
    public function show(): int
    {
        return Order::age();
    }
}
//- /src/Both.php
<?php
namespace App\Web;

use App\Order;

function both(): int
{
    return Order::age() + count([new Order()]);
}
"#,
        expect![[r#"
            //- src/Order.php
            <?php
            namespace App;

            use App\Time\Zone;
            use App\Unused\Before;

            class Order
            {
                public function text(): Zone { return new Zone(); }
            }
            //- src/Page.php
            <?php
            namespace App\Web;

            use App\Time\Clock;

            class Page
            {
                public function show(): int
                {
                    return Clock::now();
                }
            }
            //- src/Both.php
            <?php
            namespace App\Web;

            use App\Order;
            use App\Time\Clock;

            function both(): int
            {
                return Clock::now() + count([new Order()]);
            }
        "#]],
    );
}

/// The block and one of the blank lines around it.
#[test]
fn the_only_import_leaves_one_blank_line_behind() {
    check(
        r#"
//- /src/Order.php
<?php
namespace App;

class Order
{
    public static function @at@size(): int { return 1; }
}
//- /src/Page.php
<?php
namespace App\Web;

use App\Order;

class Page
{
    public function show(): int { return Order::size(); }
}
"#,
        expect![[r#"
            //- src/Order.php
            <?php
            namespace App;

            class Order
            {
            }
            //- src/Page.php
            <?php
            namespace App\Web;

            class Page
            {
                public function show(): int { return 1; }
            }
        "#]],
    );
}

#[test]
fn an_import_the_new_code_names_stays() {
    check(
        r#"
//- /src/Rate.php
<?php
namespace App\Tax;

class Rate { public static function of(int $n): int { return $n; } }
//- /src/Order.php
<?php
namespace App;

use App\Tax\Rate;

class Order
{
    private function @at@rated(int $n): int { return Rate::of($n); }

    public function one(): int { return $this->rated(2); }
}
"#,
        expect![[r#"
            //- src/Order.php
            <?php
            namespace App;

            use App\Tax\Rate;

            class Order
            {
                public function one(): int { return Rate::of(2); }
            }
        "#]],
    );
}

/// A group is left to whoever knows how it should look, and a namespace block has its own lines.
#[test]
fn only_a_line_of_its_own_is_taken_out() {
    check(
        r#"
//- /src/Time.php
<?php
namespace App\Time;

class Clock {}
class Zone {}
//- /src/Order.php
<?php
namespace App;

use App\Time\{Clock, Zone};
use App\Time\Clock as Watch;

class Order
{
    private function @at@age(Clock $clock, ?Watch $watch = null): int { return 1; }

    public function one(Clock $clock, Zone $zone): int { return $this->age($clock); }
}
"#,
        expect![[r#"
            //- src/Order.php
            <?php
            namespace App;

            use App\Time\{Clock, Zone};

            class Order
            {
                public function one(Clock $clock, Zone $zone): int { return 1; }
            }
        "#]],
    );
}

#[test]
fn a_parameter_takes_the_import_of_its_type_along() {
    expect![[r#"
        //- src/Order.php
        <?php
        namespace App;

        use App\Mail\Style;

        class Order
        {
            public function send(int $id, Style $style): int { return $id . $style; }
        }
        //- src/Page.php
        <?php
        namespace App\Web;

        use App\Mail\Style;
        use App\Order;

        function page(Order $order): void
        {
            $order->send(1, new Style());
        }
        note: 1 removed argument called something: check that nothing relied on the call.
    "#]]
    .assert_eq(&changed_by(
        on_a_parameter,
        r#"
//- /src/Mail.php
<?php
namespace App\Mail;

class Mailer {}
class Style {}
//- /src/Order.php
<?php
namespace App;

use App\Mail\Mailer;
use App\Mail\Style;

class Order
{
    /**
     * @param Mailer $mailer
     */
    public function send(int $id, @at@Mailer $mailer, Style $style): int { return $id . $style; }
}
//- /src/Page.php
<?php
namespace App\Web;

use App\Mail\Mailer;
use App\Mail\Style;
use App\Order;

function page(Order $order): void
{
    $order->send(1, new Mailer(), new Style());
}
"#,
        "Remove parameter $mailer and its arguments",
        None,
        None,
    ));
}

/// PHP reads `order` as `Order`, so the words are compared without regard to case.
#[test]
fn a_variable_named_after_the_class_is_not_the_class() {
    check(
        r#"
//- /src/Order.php
<?php
namespace App;

class Order { public int $order = 1; }
//- /src/Page.php
<?php
namespace App\Web;

use App\Order;

class Page
{
    private function @at@number(Order $order): int { return $order->order + 1; }

    public function show($order): int { return $this->number($order); }
}
"#,
        expect![[r#"
            //- src/Page.php
            <?php
            namespace App\Web;

            class Page
            {
                public function show($order): int { return $order->order + 1; }
            }
        "#]],
    );
}
