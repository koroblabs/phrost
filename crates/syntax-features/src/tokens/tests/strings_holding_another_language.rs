//! A quoted string holding a query or markup is painted in that language, read off how the text
//! begins -- no editor injects a grammar into a quoted string. A string that only begins like one,
//! and prose, keep the string colour.

use expect_test::expect;

use super::check;

#[test]
fn an_interpolated_query_is_painted_as_sql() {
    check(
        r#"<?php
$sql = "
  SELECT DISTINCT p.entity_id AS pid, COUNT(*) total
  FROM parcel__owner p
  INNER JOIN parcel_data d ON d.pid = p.entity_id
  WHERE p.deleted = 0 AND d.kind = 'barn' -- only barns
    AND d.code = :code
  ORDER BY pid {$order}
";
"#,
        expect![[r#"
            1:0      <?php            keyword    
            2:0      $sql             variable   
            3:2      SELECT           keyword    
            3:9      DISTINCT         keyword    
            3:30     AS               keyword    
            3:38     COUNT            function   
            4:2      FROM             keyword    
            5:2      INNER            keyword    
            5:8      JOIN             keyword    
            5:27     ON               keyword    
            6:2      WHERE            keyword    
            6:20     0                number     
            6:22     AND              keyword    
            6:35     'barn'           string     
            6:42     -- only barns    comment    
            7:4      AND              keyword    
            7:17     :code            parameter  
            8:2      ORDER            keyword    
            8:8      BY               keyword    
            8:16     $order           variable   
        "#]],
    );
}

#[test]
fn a_single_quoted_query_and_a_markup_string() {
    check(
        r#"<?php
$a = 'UPDATE crate SET weight = 12.5 WHERE id = ?';
$b = '<a class="link" href="/x">Open</a><!-- note -->';
$c = 'Select a date from the list';
"#,
        expect![[r#"
            1:0      <?php            keyword    
            2:0      $a               variable   
            2:5      '                string     
            2:6      UPDATE           keyword    
            2:19     SET              keyword    
            2:32     12.5             number     
            2:37     WHERE            keyword    
            2:49     '                string     
            3:0      $b               variable   
            3:5      '                string     
            3:7      a                type       
            3:9      class            property   
            3:15     "link"           string     
            3:22     href             property   
            3:27     "/x"             string     
            3:38     a                type       
            3:40     <!-- note -->    comment    
            3:53     '                string     
            4:0      $c               variable   
            4:5      'Select a date from the list' string     
        "#]],
    );
}

/// Prose that begins with a statement's first word stays a string: a clause found only inside a
/// word, a sentence in lower case with nothing a query writes, and a word that is never a statement.
#[test]
fn prose_that_begins_like_a_statement_stays_a_string() {
    check(
        r#"<?php
$a = ['update your settings', 'replace the asset', 'create a preview', 'show all'];
$b = ['select one from the list', 'delete it from here'];
$c = ['select id, name from t', 'update t set a = 1'];
"#,
        expect![[r#"
            1:0      <?php            keyword    
            2:0      $a               variable   
            2:6      'update your settings' string     
            2:30     'replace the asset' string     
            2:51     'create a preview' string     
            2:71     'show all'       string     
            3:0      $b               variable   
            3:6      'select one from the list' string     
            3:34     'delete it from here' string     
            4:0      $c               variable   
            4:6      '                string     
            4:7      select           keyword    
            4:23     from             keyword    
            4:29     '                string     
            4:32     '                string     
            4:33     update           keyword    
            4:42     set              keyword    
            4:50     1                number     
            4:51     '                string     
        "#]],
    );
}
