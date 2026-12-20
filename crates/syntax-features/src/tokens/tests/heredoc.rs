//! A heredoc, which is one token spanning many lines.
//!
//! The shape that breaks a highlighter rather than dimming it: a client is sent absolute ranges and
//! turns each into a line and a column itself, so a token that crosses a line boundary is the one
//! case where being wrong about a range is visible as *the rest of the file* losing its colour.
//!
//! And the one string whose contents are routinely another language. `<<<TWIG` is written to get Twig
//! highlighting, which no client injects reliably into PHP, so the label decides: a markup body is
//! painted as markup, a query as SQL, and any other body is left to the client's own grammar -- a
//! flat string token per line is what takes the tags away. The Twig tags themselves are the index
//! layer's to draw over the markup, since only it knows which strings a project renders.

use expect_test::expect;

use super::check;

#[test]
fn a_markup_heredocs_body_is_painted_as_markup() {
    check(
        r#"<?php

namespace App;

class Mail
{
    protected string $template = <<<TWIG
        <div style="padding: 0 1rem;">
            <p>Hello, #{{ name }}</p>
        </div>
        TWIG;

    public function after(): string
    {
        return $this->template;
    }
}
"#,
        expect![[r#"
            1:0      <?php            keyword    
            3:0      namespace        keyword    
            3:10     App              namespace  
            5:0      class            keyword    
            5:6      Mail             class      declaration
            7:4      protected        keyword    
            7:14     string           type       
            7:21     $template        property   declaration
            7:33     <<<TWIG          string     
            8:9      div              type       
            8:13     style            property   
            8:19     "padding: 0 1rem;" string     
            9:13     p                type       
            9:35     p                type       
            10:10    div              type       
            11:0             TWIG     string     
            13:4     public           keyword    
            13:11    function         keyword    
            13:20    after            method     declaration
            13:29    string           type       
            15:8     return           keyword    
            15:15    $this            keyword    
            15:22    template         property   
        "#]],
    );
}

#[test]
fn a_query_heredoc_is_painted_as_sql_and_its_variables_are_variables() {
    // A heredoc's body and a double-quoted string's chunks come back from the lexer as the same kind,
    // so the rule about one must not reach the other. And a `$name` inside a heredoc *is* PHP -- the
    // language interpolates it, so it is coloured wherever it is written.
    check(
        r#"<?php

$greeting = "Hello, $name and $other";

$sql = <<<SQL
    SELECT * FROM t WHERE id = $id
    SQL;
"#,
        expect![[r#"
            1:0      <?php            keyword    
            3:0      $greeting        variable   
            3:13     Hello,           string     
            3:20     $name            variable   
            3:25      and             string     
            3:30     $other           variable   
            5:0      $sql             variable   
            5:7      <<<SQL           string     
            6:4      SELECT           keyword    
            6:13     FROM             keyword    
            6:20     WHERE            keyword    
            6:31     $id              variable   
            7:0          SQL          string     
        "#]],
    );
}
