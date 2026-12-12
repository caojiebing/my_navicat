use crate::{
    dataset::{invalid, Relation},
    design::checked,
    model::{Engine, Result},
};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct VisualQuery {
    tables: Vec<Relation>,
    joins: Vec<Join>,
    outputs: Vec<Output>,
    filters: Vec<Condition>,
    having: Vec<Condition>,
    orders: Vec<Order>,
    grouped: bool,
    limit: usize,
    #[serde(default)]
    unions: Vec<Branch>,
}
#[derive(Deserialize)]
struct Branch {
    all: bool,
    design: VisualQuery,
}
#[derive(Deserialize)]
struct Pair {
    left: String,
    right: String,
}
#[derive(Deserialize)]
struct Join {
    kind: String,
    #[serde(default)]
    extra: Vec<Pair>,
    left: String,
    right: String,
}
#[derive(Deserialize)]
struct Output {
    field: String,
    aggregate: String,
}
#[derive(Deserialize)]
struct Condition {
    field: String,
    op: String,
    value: String,
    numeric: bool,
    source: Option<Box<VisualQuery>>,
    or: bool,
}
#[derive(Deserialize)]
struct Order {
    field: String,
    descending: bool,
}

// An editor preview must be a standalone script. No user text is accepted as SQL.
fn literal(engine: Engine, c: &Condition) -> Result<String> {
    let v = &c.value;
    if c.numeric {
        if !v.parse::<f64>().is_ok_and(f64::is_finite)
            || !v.bytes().all(|b| b"0123456789.+-eE".contains(&b))
        {
            return Err(invalid("请输入有效数字"));
        }
        return Ok(v.clone());
    }
    if v.chars().any(char::is_control) {
        return Err(invalid("筛选值不能包含控制字符"));
    }
    let text = v.replace('\'', "''");
    Ok(match engine {
        Engine::Postgres => format!("E'{}'", text.replace('\\', "\\\\")),
        Engine::SqlServer => format!("N'{text}'"),
        Engine::Mysql if text.contains('\\') => {
            let hex = v
                .as_bytes()
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<String>();
            format!("CONVERT(X'{hex}' USING utf8mb4)")
        }
        Engine::Mysql => format!("'{text}'"),
    })
}

fn conditions(
    engine: Engine,
    database: &str,
    rows: &[Condition],
    field: impl Fn(&str) -> Result<String>,
) -> Result<String> {
    let mut text = String::new();
    for c in rows {
        let lhs = field(&c.field)?;
        let op = c.op.as_str();
        let part = match op {
            "IN" | "NOT IN" => {
                let sub = c
                    .source
                    .as_ref()
                    .ok_or_else(|| invalid("请选择单列子查询"))?;
                let query = branch(engine, database, sub, 1)?;
                format!("{lhs} {op} (\n{query}\n)")
            }
            "IS NULL" | "IS NOT NULL" => format!("{lhs} {op}"),
            "=" | "<>" | ">" | "<" | ">=" | "<=" | "LIKE" => {
                format!("{lhs} {op} {}", literal(engine, c)?)
            }
            _ => return Err(invalid("无效的比较方式")),
        };
        text = if text.is_empty() {
            part
        } else {
            let connector = if c.or { "OR" } else { "AND" };
            format!("({text} {connector} {part})")
        };
    }
    Ok(text)
}

fn field(engine: Engine, key: &str, count: usize) -> Result<(usize, String)> {
    let (index, name) = key.split_once('.').ok_or_else(|| invalid("请选择字段"))?;
    let i = index
        .parse::<usize>()
        .ok()
        .filter(|n| *n < count)
        .ok_or_else(|| invalid("字段对应的表已移除"))?;
    Ok((i, format!("t{}.{}", i + 1, checked(engine, name)?)))
}

pub fn compile(engine: Engine, q: VisualQuery) -> Result<String> {
    Ok(render(engine, &q, false)? + ";")
}

// Embedded designs contribute their full relation. Only the outer query limits and sorts.
fn branch(engine: Engine, database: &str, q: &VisualQuery, width: usize) -> Result<String> {
    if q.tables.first().is_none_or(|t| t.database != database) {
        return Err(invalid("组合方案必须来自同一数据库"));
    }
    if width == 0 || q.outputs.len() != width {
        return Err(invalid(
            "请明确选择输出字段，联合查询列数须一致，子查询只能输出一列",
        ));
    }
    if !q.unions.is_empty()
        || q.filters
            .iter()
            .chain(&q.having)
            .any(|c| c.source.is_some())
    {
        return Err(invalid("组合方案暂不支持多层嵌套"));
    }
    render(engine, q, true)
}

fn render(engine: Engine, q: &VisualQuery, embedded: bool) -> Result<String> {
    let n = q.tables.len();
    if n == 0 || q.joins.len() != n - 1 || !(1..=10000).contains(&q.limit) {
        return Err(invalid("请选择表，返回行数限 1 到 10000"));
    }
    if q.filters.len() + q.having.len() > 64 {
        return Err(invalid("筛选条件最多 64 个"));
    }
    let mut from = String::new();
    for (i, t) in q.tables.iter().enumerate() {
        t.validate(engine)?;
        if t.database != q.tables[0].database {
            return Err(invalid("只能关联同一数据库中的对象"));
        }
        let relation = format!("{} AS t{}", t.qualified(engine), i + 1);
        if i == 0 {
            from = relation;
            continue;
        }
        let join = &q.joins[i - 1];
        let kind = join.kind.as_str();
        if !matches!(kind, "INNER" | "LEFT" | "RIGHT") {
            return Err(invalid("无效的关联类型"));
        }
        let pair = |a: &str, b: &str| -> Result<String> {
            let (_, left) = field(engine, a, i)?;
            let (other, right) = field(engine, b, n)?;
            if other != i {
                return Err(invalid("请将新表与前面的表关联"));
            }
            Ok(format!("{left} = {right}"))
        };
        let mut keys = vec![pair(&join.left, &join.right)?];
        for p in &join.extra {
            let key = pair(&p.left, &p.right)?;
            if keys.contains(&key) {
                return Err(invalid("关联条件重复"));
            }
            keys.push(key);
        }
        from.push_str(&format!(
            "\n{kind} JOIN {relation} ON {}",
            keys.join(" AND ")
        ));
    }
    let column = |key: &str| field(engine, key, n).map(|(_, sql)| sql);
    let grouped = q.grouped || q.outputs.iter().any(|o| !o.aggregate.is_empty());
    let mut groups = vec![];
    let mut output = vec![];
    for item in &q.outputs {
        let name = column(&item.field)?;
        match item.aggregate.as_str() {
            "" => {
                if grouped && !groups.contains(&name) {
                    groups.push(name.clone())
                }
                output.push(name)
            }
            op @ ("COUNT" | "SUM" | "AVG" | "MIN" | "MAX") => output.push(format!("{op}({name})")),
            _ => return Err(invalid("无效的聚合函数")),
        }
    }
    if grouped && output.is_empty() {
        return Err(invalid("请先选择分组字段"));
    }
    let expr = |s: &str| {
        s.parse::<usize>()
            .ok()
            .and_then(|i| output.get(i))
            .cloned()
            .ok_or_else(|| invalid("请重新选择输出字段"))
    };
    let combined = !q.unions.is_empty();
    let top = if !embedded && engine == Engine::SqlServer {
        format!(" TOP ({})", q.limit)
    } else {
        String::new()
    };
    let fields = if output.is_empty() {
        "*".into()
    } else {
        output.join(", ")
    };
    let prefix = if combined { "" } else { &top };
    let mut sql = format!("SELECT{prefix} {fields}\nFROM {from}");
    if !q.filters.is_empty() {
        sql.push_str(&format!(
            "\nWHERE {}",
            conditions(engine, &q.tables[0].database, &q.filters, column)?
        ))
    }
    if !groups.is_empty() {
        sql.push_str(&format!("\nGROUP BY {}", groups.join(", ")))
    }
    if !q.having.is_empty() {
        if !grouped {
            return Err(invalid("HAVING 需要先分组或聚合"));
        }
        sql.push_str(&format!(
            "\nHAVING {}",
            conditions(engine, &q.tables[0].database, &q.having, expr)?
        ))
    }
    if embedded {
        return Ok(sql);
    }
    for u in &q.unions {
        let op = if u.all { "UNION ALL" } else { "UNION" };
        let part = branch(engine, &q.tables[0].database, &u.design, output.len())?;
        sql.push_str(&format!("\n{op}\n{part}"));
    }
    if combined && engine == Engine::SqlServer {
        let names = (1..=output.len())
            .map(|i| format!("col{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        sql = format!("SELECT{top} * FROM (\n{sql}\n) AS combined ({names})");
    }
    let mut orders = vec![];
    let mut used = std::collections::HashSet::new();
    for sort in &q.orders {
        let value = if output.is_empty() {
            column(&sort.field)?
        } else {
            let name = expr(&sort.field)?;
            if combined {
                (sort.field.parse::<usize>().unwrap() + 1).to_string()
            } else {
                name
            }
        };
        if !used.insert(value.clone()) {
            return Err(invalid("排序字段不能重复"));
        }
        let direction = if sort.descending { "DESC" } else { "ASC" };
        orders.push(format!("{value} {direction}"));
    }
    if !orders.is_empty() {
        sql.push_str(&format!("\nORDER BY {}", orders.join(", ")))
    }
    if engine != Engine::SqlServer {
        sql.push_str(&format!("\nLIMIT {}", q.limit))
    }
    Ok(sql)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(engine: Engine) -> VisualQuery {
        let schema = if engine == Engine::Mysql {
            None
        } else {
            Some("app")
        };
        serde_json::from_value(serde_json::json!({
            "tables":[{"database":"lab","schema":schema,"name":"customer"},{"database":"lab","schema":schema,"name":"orders"}],
            "joins":[{"kind":"LEFT","left":"0.id","right":"1.owner"}],
            "outputs":[{"field":"0.name","aggregate":""},{"field":"1.amount","aggregate":"SUM"}],
            "filters":[{"field":"0.name","op":"=","value":"O'Brien","numeric":false,"or":false},{"field":"1.id","op":"IS NULL","value":"","numeric":false,"or":true}],
            "grouped":false,"having":[{"field":"1","op":">","value":"20","numeric":true,"or":false}],
            "orders":[{"field":"1","descending":true},{"field":"0","descending":false}],"limit":50
        })).unwrap()
    }
    #[test]
    fn compound_queries() {
        for engine in [Engine::Mysql, Engine::SqlServer, Engine::Postgres] {
            let mut q = sample(engine);
            q.joins[0].extra.push(Pair {
                left: "0.tenant".into(),
                right: "1.tenant".into(),
            });
            let mut sub = sample(engine);
            sub.outputs.truncate(1);
            sub.having.clear();
            q.filters[0].op = "NOT IN".into();
            q.filters[0].source = Some(Box::new(sub));
            q.unions.push(Branch {
                all: true,
                design: sample(engine),
            });
            q.unions.push(Branch {
                all: false,
                design: sample(engine),
            });
            let sql = compile(engine, q).unwrap();
            for clause in [
                " AND t1.",
                "NOT IN (",
                "UNION ALL",
                "\nUNION\n",
                "ORDER BY 2 DESC, 1 ASC",
            ] {
                assert!(sql.contains(clause), "{sql}");
            }
            assert_eq!(sql.matches("ORDER BY").count(), 1);
            assert_eq!(
                sql.matches("LIMIT ").count() + sql.matches("TOP (").count(),
                1
            );
        }
    }
    #[test]
    fn rejects_invalid_branches() {
        let mut q = sample(Engine::Mysql);
        q.unions.push(Branch {
            all: false,
            design: sample(Engine::Mysql),
        });
        q.unions[0].design.outputs.clear();
        assert!(render(Engine::Mysql, &q, false).is_err());
        q.unions[0].design = sample(Engine::Mysql);
        q.unions[0].design.tables[0].database = "other".into();
        assert!(render(Engine::Mysql, &q, false).is_err());
        q.unions.clear();
        q.filters[0].op = "IN".into();
        q.filters[0].source = Some(Box::new(sample(Engine::Mysql)));
        assert!(render(Engine::Mysql, &q, false).is_err());
    }
    #[test]
    fn grouped_join_for_all_engines() {
        for engine in [Engine::Mysql, Engine::Postgres, Engine::SqlServer] {
            let s = compile(engine, sample(engine)).unwrap();
            for clause in [
                "LEFT JOIN",
                "O''Brien",
                " OR ",
                "GROUP BY",
                "HAVING SUM",
                " > 20",
                " DESC, ",
                " ASC",
            ] {
                assert!(s.contains(clause), "{s}")
            }
            assert_eq!(s.contains("TOP (50)"), engine == Engine::SqlServer);
            assert_eq!(s.contains("LIMIT 50"), engine != Engine::SqlServer);
        }
    }
    #[test]
    fn quotes_values_and_keeps_numeric_precision() {
        let mut q = sample(Engine::Mysql);
        q.filters[0].value = "a\\b".into();
        q.having[0].value = "9007199254740993".into();
        let sql = compile(Engine::Mysql, q).unwrap();
        assert!(sql.contains("CONVERT(X'615C62' USING utf8mb4)"));
        assert!(sql.contains("> 9007199254740993"));
        let mut q = sample(Engine::SqlServer);
        q.outputs[0].field = "0.a]b".into();
        let sql = compile(Engine::SqlServer, q).unwrap();
        assert!(sql.contains("t1.[a]]b]"));
        assert!(sql.contains("N'O''Brien'"));
    }

    #[test]
    fn invalid_fields_operators_and_values_are_rejected() {
        let e = Engine::Postgres;
        let mut q = sample(e);
        q.joins[0].left = "1.id".into();
        assert!(compile(e, q).is_err());
        let mut q = sample(e);
        q.tables[1].database = "other".into();
        assert!(compile(e, q).is_err());
        let mut q = sample(e);
        q.filters[0].op = "raw".into();
        assert!(compile(e, q).is_err());
        let mut q = sample(e);
        q.having[0].value = "20;".into();
        assert!(compile(e, q).is_err());
        let mut q = sample(e);
        q.orders[1].field = "1".into();
        assert!(compile(e, q).is_err());
    }
}
