//! A template two calls render, one of them handing a variable whose value nothing describes.
//!
//! The variable is whatever each call hands it, and the call that could not be read still hands it
//! *something*. Leaving that call out made the other one's class look like the whole answer: a
//! partial was told its `$report` is only ever an `Invoice`, so completion offered nothing else and a
//! check below it read the one class as certain. It joins as `mixed`, as a local's join does.

use expect_test::expect;

use crate::tests::Fixture;

const PROJECT: &str = r#"
//- /composer.json
{"type": "project", "autoload": {"psr-4": {"App\\": "app/"}}}

//- /artisan
#!/usr/bin/env php

//- /bootstrap/app.php
<?php

//- /app/Models/Invoice.php
<?php
namespace App\Models;

class Invoice
{
    public string $number = '';
}

//- /app/Models/Receipt.php
<?php
namespace App\Models;

class Receipt
{
    public string $number = '';
}

//- /app/Http/InvoiceController.php
<?php
namespace App\Http;

use App\Models\Invoice;

class InvoiceController
{
    public function show(Invoice $invoice)
    {
        return view('billing.summary', ['report' => $invoice]);
    }
}

//- /app/Http/ReceiptController.php
<?php
namespace App\Http;

use App\Models\Receipt;

class ReceiptController
{
    public function show(Receipt $receipt)
    {
        return view('billing.receipt', ['report' => $receipt]);
    }
}

//- /app/Http/LegacyController.php
<?php
namespace App\Http;

class LegacyController
{
    public function show($id)
    {
        $found = $this->locate($id);
        return view('billing.summary', ['report' => $found]);
    }

    private function locate($id)
    {
        return cache()->get('report.' . $id);
    }
}

//- /resources/views/billing/summary.blade.php
<section>{{ $rep@summary@ort->number }}</section>

//- /resources/views/billing/receipt.blade.php
<section>{{ $rep@receipt@ort->number }}</section>
"#;

#[tokio::test]
async fn a_value_nothing_describes_keeps_the_others_from_reading_as_certain() {
    let summary = "resources/views/billing/summary.blade.php";
    let receipt = "resources/views/billing/receipt.blade.php";
    let mut server = Fixture::started(PROJECT, summary).await;
    server.open(receipt).await;
    server.settle().await;

    let card = |response: lspkit_runtime::protocol::jsonrpc::Response| {
        response
            .result()
            .and_then(|result| result["contents"]["value"].as_str().map(str::to_owned))
            .unwrap_or_else(|| "(no hover)".to_owned())
    };
    // Two calls, one of them handing a value nothing describes.
    let mixed = card(server.hover(summary, "summary").await);
    // The control: one call, its class known.
    let known = card(server.hover(receipt, "receipt").await);

    expect![[r#"
        (
            "```php\nmixed $report\n```",
            "```php\nReceipt $report\n```",
        )
    "#]]
    .assert_debug_eq(&(mixed, known));
}
