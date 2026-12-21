//! `$orders.foreach`, `$user.ifNull`: a statement written after the value it is about.

use expect_test::expect;

use crate::tests::{Query, check};

/// A method over a shop's orders whose last line is `line`, in a file laid out as Drupal does.
fn shop(line: &str) -> String {
    format!(
        r#"
//- /src/Order.php
<?php
namespace Shop;

class Order {{
  /** @var list<Line> */
  public array $lines = [];
}}

class Line {{}}

class SoldOut implements \Throwable {{}}

function iffy(): string {{ return ''; }}

//- /src/Throwable.php
<?php
interface Throwable {{}}

//- /src/Basket.php
<?php
namespace Shop;

class Basket {{
  const array OPEN_STATES = ['new', 'paid'];

  /** @return list<Order> */
  public function getOpenOrders(): array {{ return []; }}

  public function owner(): ?Order {{ return NULL; }}

  public function find(int $id): Order {{ return new Order(); }}

  /**
   * @param array<int, Order> $history
   * @param array<string, Line> $data
   */
  public function show(array $history, array $data, array $result, string $title, SoldOut $failure, Order $only): void {{
    $count = 1;
    {line}
  }}
}}
"#
    )
}

fn offered(line: &str, expect: expect_test::Expect) {
    check(
        &shop(line),
        &[Query::completion("after the dot", "here")],
        expect,
    );
}

#[test]
fn a_list_is_walked_by_one_of_what_it_names() {
    offered(
        "$this->getOpenOrders().fore@here@",
        expect![[r#"
        after the dot
        - foreach [keyword]  foreach ($this->getOpenOrders() as $openOrder)  insert `foreach ($this->getOpenOrders() as $openOrder) {\n      |\n    }`
        - foreachKey [keyword]  foreach ($this->getOpenOrders() as $key => $openOrder)  insert `foreach ($this->getOpenOrders() as $key => $openOrder) {\n      |\n    }`
        - ... and the client must ask again
        - accepting the first leaves `foreach ($this->getOpenOrders() as $openOrder) {\n      |\n    }`
    "#]],
    );
}

/// Nothing in the name is a plural, so the class of what is in it names the variable.
#[test]
fn a_name_that_is_no_plural_leaves_it_to_the_class() {
    offered(
        "$data.foreach@here@",
        expect![[r#"
        after the dot
        - foreach [keyword]  foreach ($data as $line)  insert `foreach ($data as $line) {\n      |\n    }`
        - foreachKey [keyword]  foreach ($data as $key => $line)  insert `foreach ($data as $key => $line) {\n      |\n    }`
        - ... and the client must ask again
        - accepting the first leaves `foreach ($data as $line) {\n      |\n    }`
    "#]],
    );
}

/// A constant, a key, an acronym and one of many are names too.
#[test]
fn every_name_a_value_ends_in_is_read() {
    offered(
        "self::OPEN_STATES.foreac@here@",
        expect![[r#"
        after the dot
        - foreach [keyword]  foreach (self::OPEN_STATES as $openState)  insert `foreach (self::OPEN_STATES as $openState) {\n      |\n    }`
        - foreachKey [keyword]  foreach (self::OPEN_STATES as $key => $openState)  insert `foreach (self::OPEN_STATES as $key => $openState) {\n      |\n    }`
        - ... and the client must ask again
        - accepting the first leaves `foreach (self::OPEN_STATES as $openState) {\n      |\n    }`
    "#]],
    );
    offered(
        "$result['errors'].foreac@here@",
        expect![[r#"
        after the dot
        - foreach [keyword]  foreach ($result['errors'] as $error)  insert `foreach ($result['errors'] as $error) {\n      |\n    }`
        - foreachKey [keyword]  foreach ($result['errors'] as $key => $error)  insert `foreach ($result['errors'] as $key => $error) {\n      |\n    }`
        - ... and the client must ask again
        - accepting the first leaves `foreach ($result['errors'] as $error) {\n      |\n    }`
    "#]],
    );
    offered(
        "$orders[$title].var@here@",
        expect![[r#"
        after the dot
        - var [keyword]  $order = $orders[$title];  insert `$order = $orders[$title];`
        - ... and the client must ask again
        - accepting the first leaves `$order = $orders[$title];`
    "#]],
    );
    offered(
        "$history[0].var@here@",
        expect![[r#"
        after the dot
        - var [keyword]  $order = $history[0];  insert `$order = $history[0];`
        - ... and the client must ask again
        - accepting the first leaves `$order = $history[0];`
    "#]],
    );
    offered(
        "array_keys($data).foreac@here@",
        expect![[r#"
        after the dot
        - foreach [keyword]  foreach (array_keys($data) as $key)  insert `foreach (array_keys($data) as $key) {\n      |\n    }`
        - foreachKey [keyword]  foreach (array_keys($data) as $key => $key)  insert `foreach (array_keys($data) as $key => $key) {\n      |\n    }`
        - ... and the client must ask again
        - accepting the first leaves `foreach (array_keys($data) as $key) {\n      |\n    }`
    "#]],
    );
    offered(
        "$only->getVATRates().foreac@here@",
        expect![[r#"
        after the dot
        - foreach [keyword]  foreach ($only->getVATRates() as $vatRate)  insert `foreach ($only->getVATRates() as $vatRate) {\n      |\n    }`
        - foreachKey [keyword]  foreach ($only->getVATRates() as $key => $vatRate)  insert `foreach ($only->getVATRates() as $key => $vatRate) {\n      |\n    }`
        - ... and the client must ask again
        - accepting the first leaves `foreach ($only->getVATRates() as $vatRate) {\n      |\n    }`
    "#]],
    );
}

/// `find` says nothing about what it finds, and its class does.
#[test]
fn a_call_that_names_nothing_leaves_it_to_the_class() {
    offered(
        "$this->find(1).var@here@",
        expect![[r#"
        after the dot
        - var [keyword]  $order = $this->find(1);  insert `$order = $this->find(1);`
        - ... and the client must ask again
        - accepting the first leaves `$order = $this->find(1);`
    "#]],
    );
}

/// Everything there is, for a value that may be null and has a name to give a variable.
#[test]
fn what_may_be_null_is_asked_about() {
    offered(
        "$this->owner().i@here@",
        expect![[r#"
        after the dot
        - if [keyword]  if ($this->owner())  insert `if ($this->owner()) {\n      |\n    }`
        - ifNot [keyword]  if (!$this->owner())  insert `if (!$this->owner()) {\n      |\n    }`
        - ifNull [keyword]  if ($this->owner() === NULL)  insert `if ($this->owner() === NULL) {\n      |\n    }`
        - ifNotNull [keyword]  if ($this->owner() !== NULL)  insert `if ($this->owner() !== NULL) {\n      |\n    }`
        - ... and the client must ask again
        - accepting the first leaves `if ($this->owner()) {\n      |\n    }`
    "#]],
    );
    offered(
        "$this->owner().var@here@",
        expect![[r#"
        after the dot
        - var [keyword]  $owner = $this->owner();  insert `$owner = $this->owner();`
        - ... and the client must ask again
        - accepting the first leaves `$owner = $this->owner();`
    "#]],
    );
    offered(
        "$this->owner().ret@here@",
        expect![[r#"
        after the dot
        - return [keyword]  return $this->owner();  insert `return $this->owner();`
        - ... and the client must ask again
        - accepting the first leaves `return $this->owner();`
    "#]],
    );
}

/// A string is neither walked nor null.
#[test]
fn a_string_is_not_walked() {
    offered(
        "$title.fore@here@",
        expect![[r#"
        after the dot
        - (nothing offered)
    "#]],
    );
    offered(
        "$title.if@here@",
        expect![[r#"
        after the dot
        - if [keyword]  if ($title)  insert `if ($title) {\n      |\n    }`
        - ifNot [keyword]  if (!$title)  insert `if (!$title) {\n      |\n    }`
        - ... and the client must ask again
        - accepting the first leaves `if ($title) {\n      |\n    }`
    "#]],
    );
}

#[test]
fn only_a_throwable_is_thrown() {
    offered(
        "$failure.thr@here@",
        expect![[r#"
        after the dot
        - throw [keyword]  throw $failure;  insert `throw $failure;`
        - ... and the client must ask again
        - accepting the first leaves `throw $failure;`
    "#]],
    );
    offered(
        "$only.thr@here@",
        expect![[r#"
        after the dot
        - (nothing offered)
    "#]],
    );
}

/// The control: part of a larger statement it is a concatenation, which takes any name.
#[test]
fn a_concatenation_something_takes_is_left_alone() {
    offered(
        "echo $title.iff@here@;",
        expect![[r#"
        after the dot
        - iffy [function]  Shop\iffy
        - ... and the client must ask again
        - accepting the first leaves `echo $title.iffy;`
    "#]],
    );
    offered(
        "$count = $title.iff@here@",
        expect![[r#"
        after the dot
        - iffy [function]  Shop\iffy
        - ... and the client must ask again
        - accepting the first leaves `$count = $title.iffy`
    "#]],
    );
}

/// Two loops over the same list name their variable the same.
#[test]
fn a_name_the_code_below_binds_again_is_free() {
    offered(
        "$orders = $this->getOpenOrders();\n    $orders.foreac@here@\n    foreach ($orders as $order) { echo $order; }",
        expect![[r#"
            after the dot
            - foreach [keyword]  foreach ($orders as $order)  insert `foreach ($orders as $order) {\n      |\n    }`
            - foreachKey [keyword]  foreach ($orders as $key => $order)  insert `foreach ($orders as $key => $order) {\n      |\n    }`
            - ... and the client must ask again
            - accepting the first leaves `foreach ($orders as $order) {\n      |\n    }`
        "#]],
    );
}

/// The value read after the loop keeps its name.
#[test]
fn a_name_still_read_below_is_not_taken() {
    offered(
        "$order = $only;\n    $orders = $this->getOpenOrders();\n    $orders.foreac@here@\n    echo $order;",
        expect![[r#"
            after the dot
            - foreach [keyword]  foreach ($orders as $item)  insert `foreach ($orders as $item) {\n      |\n    }`
            - foreachKey [keyword]  foreach ($orders as $key => $item)  insert `foreach ($orders as $key => $item) {\n      |\n    }`
            - ... and the client must ask again
            - accepting the first leaves `foreach ($orders as $item) {\n      |\n    }`
        "#]],
    );
}

/// The keyword whole: PHP cannot parse the line, and the method around it is still read.
#[test]
fn the_whole_word_answers_as_its_start_does() {
    offered(
        "$only->lines.foreach@here@",
        expect![[r#"
        after the dot
        - foreach [keyword]  foreach ($only->lines as $line)  insert `foreach ($only->lines as $line) {\n      |\n    }`
        - foreachKey [keyword]  foreach ($only->lines as $key => $line)  insert `foreach ($only->lines as $key => $line) {\n      |\n    }`
        - ... and the client must ask again
        - accepting the first leaves `foreach ($only->lines as $line) {\n      |\n    }`
    "#]],
    );
    offered(
        "$only->lines.if@here@",
        expect![[r#"
        after the dot
        - if [keyword]  if ($only->lines)  insert `if ($only->lines) {\n      |\n    }`
        - ifNot [keyword]  if (!$only->lines)  insert `if (!$only->lines) {\n      |\n    }`
        - ... and the client must ask again
        - accepting the first leaves `if ($only->lines) {\n      |\n    }`
    "#]],
    );
    offered(
        "$only->lines.return@here@",
        expect![[r#"
        after the dot
        - return [keyword]  return $only->lines;  insert `return $only->lines;`
        - ... and the client must ask again
        - accepting the first leaves `return $only->lines;`
    "#]],
    );
}
