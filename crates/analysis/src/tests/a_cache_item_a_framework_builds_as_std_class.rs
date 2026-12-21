//! A method whose docblock writes `object` for what is always a `\stdClass`, as a framework states
//! it -- Drupal's cache and queue items.
//!
//! `CacheBackendInterface::get()` is `@return object|false` and every backend builds the item as a
//! `stdClass`; `QueueInterface::claimItem()` is `@return bool|object` and `releaseItem()` takes the
//! item back as `bool|object $item`. Read as written, every `$cache->data` was a member on `object`.
//! Read as `\stdClass`, the member is a property of the one class PHP gives any property to.

use expect_test::expect;

use super::diagnostics::check_asked_for_with;

const FIXTURE: &str = r#"
//- /src/stubs.php
<?php
class stdClass
{
    public function __get(string $name): mixed {}
}

function is_object(mixed $value): bool {}

//- /src/Cache.php
<?php
namespace Core\Cache;

interface CacheBackend
{
    /**
     * @return object|false
     */
    public function get($cid);

    /**
     * @return object|false
     */
    public function peek($cid);
}

//- /src/Queue.php
<?php
namespace Core\Queue;

interface Queue
{
    /**
     * @return bool|object
     */
    public function claimItem($lease = 3600);

    /**
     * @param bool|object $item
     */
    public function releaseItem($item);
}

interface DelayableQueue extends Queue
{
    /**
     * @param object $item
     */
    public function delayItem($item, int $delay);
}

//- /src/app.php
<?php
namespace App;

use Core\Cache\CacheBackend;
use Core\Queue\DelayableQueue;
use Core\Queue\Queue;

final class MemoryQueue implements DelayableQueue
{
    /** @var array<string, array{claimed: bool}> */
    private array $items = [];

    /**
     * {@inheritdoc}
     */
    public function claimItem($lease = 3600)
    {
        return false;
    }

    /**
     * {@inheritdoc}
     */
    public function releaseItem($item)
    {
        $this->items[$item->item_id]['claimed'] = false;
        return true;
    }

    /**
     * {@inheritdoc}
     */
    public function delayItem($item, int $delay)
    {
        $this->items[$item->item_id]['claimed'] = false;
        return true;
    }
}

function read(CacheBackend $cache, Queue $queue): void
{
    $hit = $cache->get('rates');
    if ($hit !== false) {
        echo $hit->data;
    }
    $item = $queue->claimItem();
    if (is_object($item)) {
        echo $item->item_id;
    }
    $other = $cache->peek('rates');
    if ($other !== false) {
        echo $other->data;
    }
}
"#;

#[test]
fn a_cache_item_is_a_std_class_where_the_framework_says_so() {
    check_asked_for_with(
        FIXTURE,
        &["member-on-object"],
        |world| {
            world.set_std_class_items(&[
                ("Core\\Cache\\CacheBackend", "get"),
                ("Core\\Queue\\Queue", "claimItem"),
                ("Core\\Queue\\Queue", "releaseItem"),
                ("Core\\Queue\\DelayableQueue", "delayItem"),
            ])
        },
        expect![[r#"
            52:22-52:26 warning [member-on-object] Nothing declares $data on object, which names no class
        "#]],
    );
}
