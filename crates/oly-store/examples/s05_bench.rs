//! Spike S-05 benchmark: FTS5 and sqlite-vec search latency at the SRS §12.2 scale.
//!
//! cargo run --release -p oly-store --example s05_bench [-- <dir>] [--quantized] [--fts-variants]
//!
//! SRS §10.1 indexes chunks of up to ~800 tokens, so "10k documents" means ~50k chunks
//! in `library_fts` and `library_vec`. Synthetic corpus with a fixed seed; prints Markdown tables.

use std::time::{Duration, Instant};

use rusqlite::{Connection, Statement, params};

const SEED: u64 = 0x05_5EED;
const CHUNKS: usize = 50_000;
const CHUNK_WORDS: (usize, usize) = (400, 800);
const VOCAB: usize = 8_000;
const ZIPF_S: f64 = 1.0;
/// Vocabulary ranks below this are stopwords and frequent words; queries use content words above it.
const CONTENT_RANK: usize = 60;
const RARE_RANK: usize = 3_000;
const QUERIES_PER_KIND: usize = 100;
const COMMON_TERMS: &[&str] = &["de", "projeto"];
const COMMON_REPS: usize = 30;
/// A query matching at least this many chunks (10%) is "broad": bm25 barely separates them.
const BROAD: usize = CHUNKS / 10;
const DIMS: usize = 768;
const VEC_QUERIES: usize = 100;

// Small deterministic PRNG (splitmix64): no extra dependency for a benchmark.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn below(&mut self, n: usize) -> usize {
        (self.unit() * n as f64) as usize
    }
    fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.below(hi - lo)
    }
    fn gauss(&mut self) -> f32 {
        let (u1, u2) = (self.unit().max(1e-12), self.unit());
        ((-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()) as f32
    }
}

/// Zipf sampler over ranks `0..n`: P(rank r) ∝ 1 / (r + 1)^s.
struct Zipf(Vec<f64>);
impl Zipf {
    fn new(n: usize, s: f64) -> Self {
        let mut acc = 0.0;
        Self(
            (1..=n)
                .map(|r| {
                    acc += 1.0 / (r as f64).powf(s);
                    acc
                })
                .collect(),
        )
    }
    fn sample(&self, rng: &mut Rng) -> usize {
        let u = rng.unit() * self.0[self.0.len() - 1];
        self.0.partition_point(|&c| c < u).min(self.0.len() - 1)
    }
}

/// Head: real Portuguese words, stopwords first (most frequent ranks).
const WORDS: &[&str] = &[
    "de",
    "a",
    "o",
    "que",
    "e",
    "do",
    "da",
    "em",
    "um",
    "para",
    "com",
    "não",
    "uma",
    "os",
    "no",
    "se",
    "na",
    "por",
    "mais",
    "as",
    "dos",
    "como",
    "mas",
    "ao",
    "ele",
    "das",
    "seu",
    "sua",
    "ou",
    "quando",
    "muito",
    "nos",
    "já",
    "também",
    "só",
    "pelo",
    "pela",
    "até",
    "isso",
    "entre",
    "depois",
    "sem",
    "mesmo",
    "aos",
    "seus",
    "quem",
    "nas",
    "esse",
    "eles",
    "essa",
    "num",
    "nem",
    "suas",
    "meu",
    "minha",
    "numa",
    "pelos",
    "elas",
    "qual",
    "nós",
    "lhe",
    "deles",
    "essas",
    "esses",
    "pelas",
    "este",
    "dele",
    "projeto",
    "agente",
    "tarefa",
    "biblioteca",
    "memória",
    "arquivo",
    "pasta",
    "botão",
    "tela",
    "cores",
    "paleta",
    "tipografia",
    "fonte",
    "espaçamento",
    "movimento",
    "animação",
    "transição",
    "componente",
    "cartão",
    "formulário",
    "campo",
    "menu",
    "navegação",
    "cabeçalho",
    "rodapé",
    "seção",
    "grade",
    "coluna",
    "linha",
    "margem",
    "borda",
    "sombra",
    "contraste",
    "acessibilidade",
    "leitura",
    "usuário",
    "cliente",
    "equipe",
    "rotina",
    "fluxo",
    "nó",
    "aresta",
    "canvas",
    "modelo",
    "provedor",
    "chave",
    "custo",
    "orçamento",
    "relatório",
    "resumo",
    "pesquisa",
    "busca",
    "índice",
    "versão",
    "histórico",
    "alteração",
    "revisão",
    "aprovação",
    "permissão",
    "segurança",
    "sandbox",
    "servidor",
    "instância",
    "banco",
    "consulta",
    "desempenho",
    "latência",
    "memória",
    "processo",
    "janela",
    "atalho",
    "teclado",
    "ícone",
    "imagem",
    "vídeo",
    "áudio",
    "texto",
    "parágrafo",
    "título",
    "subtítulo",
    "lista",
    "tabela",
    "gráfico",
    "painel",
    "métrica",
    "evento",
    "notificação",
    "mensagem",
    "conversa",
    "canal",
    "telegram",
    "integração",
    "conector",
    "webhook",
    "agenda",
    "horário",
    "prazo",
    "entrega",
    "marca",
    "identidade",
    "logotipo",
    "ilustração",
    "estilo",
    "tema",
    "escuro",
    "claro",
    "suave",
    "rápido",
    "lento",
    "grande",
    "pequeno",
    "primário",
    "secundário",
    "neutro",
    "quente",
    "frio",
    "vermelho",
    "azul",
    "verde",
    "amarelo",
    "laranja",
    "roxo",
    "cinza",
    "branco",
    "preto",
    "gradiente",
    "opacidade",
    "desfoque",
    "rolagem",
    "arrastar",
    "clicar",
    "abrir",
    "fechar",
    "salvar",
    "exportar",
    "importar",
    "publicar",
    "compartilhar",
    "copiar",
    "colar",
    "desfazer",
    "refazer",
    "criar",
    "editar",
    "remover",
    "mover",
    "renomear",
    "duplicar",
    "agrupar",
    "alinhar",
    "distribuir",
    "redimensionar",
    "girar",
    "escalar",
    "posição",
    "tamanho",
    "largura",
    "altura",
    "proporção",
    "densidade",
    "hierarquia",
    "ritmo",
    "contexto",
    "objetivo",
    "requisito",
    "critério",
    "decisão",
    "risco",
    "pendência",
    "ideia",
    "rascunho",
    "referência",
    "exemplo",
    "padrão",
    "regra",
    "exceção",
    "erro",
    "aviso",
    "sucesso",
    "falha",
    "tentativa",
    "resultado",
];

const SYLLABLES: &[&str] = &[
    "ba", "be", "bi", "bo", "bu", "ca", "ce", "ci", "co", "cu", "da", "de", "di", "do", "du", "fa",
    "fe", "fi", "fo", "fu", "ga", "ge", "gi", "go", "gu", "la", "le", "li", "lo", "lu", "ma", "me",
    "mi", "mo", "mu", "na", "ne", "ni", "no", "nu", "pa", "pe", "pi", "po", "pu", "ra", "re", "ri",
    "ro", "ru", "sa", "se", "si", "so", "su", "ta", "te", "ti", "to", "tu",
];

/// `VOCAB` terms: `WORDS` as the head, then distinct 3-syllable pseudo-words as the long tail.
fn vocabulary() -> Vec<String> {
    let n = SYLLABLES.len();
    let mut v: Vec<String> = WORDS.iter().map(|w| w.to_string()).collect();
    v.extend((0..VOCAB - WORDS.len()).map(|i| {
        [i / (n * n) % n, i / n % n, i % n]
            .map(|j| SYLLABLES[j])
            .concat()
    }));
    v
}

fn chunk_text(rng: &mut Rng, vocab: &[String], zipf: &Zipf) -> String {
    let n = rng.range(CHUNK_WORDS.0, CHUNK_WORDS.1 + 1);
    let mut s = String::with_capacity(n * 8);
    for i in 0..n {
        if i > 0 {
            s.push_str(if rng.below(12) == 0 { ". " } else { " " });
        }
        s.push_str(&vocab[zipf.sample(rng)]);
    }
    s
}

fn vector(rng: &mut Rng) -> Vec<u8> {
    let v: Vec<f32> = (0..DIMS).map(|_| rng.gauss()).collect();
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.iter().flat_map(|x| (x / norm).to_le_bytes()).collect()
}

fn pct(sorted: &[Duration], p: f64) -> f64 {
    let i = ((p * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len()) - 1;
    sorted[i].as_secs_f64() * 1e3
}

fn stats(mut v: Vec<Duration>) -> (f64, f64, f64) {
    v.sort();
    (pct(&v, 0.50), pct(&v, 0.95), pct(&v, 1.0))
}

type Row = (String, f64, f64, f64);

/// FTS5 query sets: (label, MATCH expressions). Each is timed separately.
type QuerySet = (String, Vec<String>);

/// Database file size after folding the WAL back into it.
fn db_mib(conn: &Connection, path: &std::path::Path) -> Result<f64, Box<dyn std::error::Error>> {
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    Ok(std::fs::metadata(path)?.len() as f64 / 1_048_576.0)
}

/// Runs a top-20 statement and counts the rows.
fn top20(q: &mut Statement, s: &str) -> rusqlite::Result<usize> {
    q.query_map([s], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
        .try_fold(0, |n, r| r.map(|_| n + 1))
}

fn fts_bench(
    conn: &Connection,
    sets: &[QuerySet],
    rows: &mut Vec<Row>,
    variant: &str,
    run: &mut dyn FnMut(&str) -> rusqlite::Result<usize>,
) -> rusqlite::Result<()> {
    let mut count = conn.prepare("SELECT count(*) FROM library_fts WHERE library_fts MATCH ?1")?;
    for (_, qs) in sets {
        for s in qs.iter().take(5) {
            run(s)?; // warm-up
        }
    }
    for (label, qs) in sets {
        let mut times = Vec::with_capacity(qs.len());
        let mut matched: Vec<i64> = Vec::with_capacity(qs.len());
        for s in qs {
            let t = Instant::now();
            run(s)?;
            times.push(t.elapsed());
            matched.push(count.query_row([s], |r| r.get(0))?);
        }
        matched.sort();
        let (p50, p95, max) = stats(times);
        rows.push((
            format!(
                "FTS5 {variant}: {label} (mediana {} pedaços casam)",
                matched[matched.len() / 2]
            ),
            p50,
            p95,
            max,
        ));
    }
    Ok(())
}

/// Times `table` two ways: the plain top-20 by bm25, and the broad-query guard (fallback):
/// probe whether the query matches ≥ `BROAD` chunks (walks rowids, no bm25) and, if so,
/// skip bm25 and return the newest 20, which FTS5 reads straight from the doclist.
fn fts_variant(
    conn: &Connection,
    sets: &[QuerySet],
    rows: &mut Vec<Row>,
    table: &str,
    label: &str,
) -> rusqlite::Result<()> {
    let top20_sql = |order: &str| {
        format!(
            "SELECT rowid, snippet({table}, 0, '[', ']', '…', 12) FROM {table}
             WHERE {table} MATCH ?1 ORDER BY {order} LIMIT 20"
        )
    };
    let mut ranked = conn.prepare(&top20_sql("rank"))?;
    let mut newest = conn.prepare(&top20_sql("rowid DESC"))?;
    let mut broad = conn.prepare(&format!(
        "SELECT 1 FROM {table} WHERE {table} MATCH ?1 LIMIT 1 OFFSET {}",
        BROAD - 1
    ))?;
    fts_bench(
        conn,
        sets,
        rows,
        &format!("{label}rank LIMIT 20"),
        &mut |s| top20(&mut ranked, s),
    )?;
    fts_bench(
        conn,
        sets,
        rows,
        &format!("{label}guarda ≥ 10%"),
        &mut |s| {
            if broad.exists([s])? {
                top20(&mut newest, s)
            } else {
                top20(&mut ranked, s)
            }
        },
    )
}

fn vec_bench(
    conn: &Connection,
    vq: &[Vec<u8>],
    rows: &mut Vec<Row>,
    label: &str,
    sql: &str,
) -> rusqlite::Result<()> {
    let mut q = conn.prepare(sql)?;
    let mut run = |v: &[u8]| -> rusqlite::Result<usize> {
        q.query_map([v], |r| r.get::<_, i64>(0))?
            .try_fold(0, |n, r| r.map(|_| n + 1))
    };
    for v in vq.iter().take(5) {
        run(v)?; // warm-up
    }
    let mut times = Vec::with_capacity(vq.len());
    for v in vq {
        let t = Instant::now();
        assert_eq!(run(v)?, 10);
        times.push(t.elapsed());
    }
    let (p50, p95, max) = stats(times);
    rows.push((label.to_string(), p50, p95, max));
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quantized = args.iter().any(|a| a == "--quantized");
    let dir = args
        .iter()
        .find(|a| !a.starts_with("--"))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("oly-s05"));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("s05.db");
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
    }

    let mut conn = oly_store::open(&path)?;
    let version: (String, String) =
        conn.query_row("SELECT sqlite_version(), vec_version()", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    println!(
        "SQLite {} | sqlite-vec {} | db {}",
        version.0,
        version.1,
        path.display()
    );

    // Schema mirrors SRS §5 (library_chunks / library_fts / library_vec).
    conn.execute_batch(
        "CREATE TABLE library_chunks (id INTEGER PRIMARY KEY, text TEXT NOT NULL);
         CREATE VIRTUAL TABLE library_fts USING fts5(text, content='library_chunks', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
         CREATE VIRTUAL TABLE library_vec USING vec0(chunk_id INTEGER PRIMARY KEY, embedding float[768]);",
    )?;

    let mut rng = Rng(SEED);
    let vocab = vocabulary();
    let zipf = Zipf::new(VOCAB, ZIPF_S);
    let mut rows: Vec<Row> = Vec::new();

    // --- FTS5 ---
    let mut phrases = Vec::with_capacity(QUERIES_PER_KIND);
    let mut words = 0usize;
    let t = Instant::now();
    let tx = conn.transaction()?;
    {
        let mut ins = tx.prepare("INSERT INTO library_chunks(id, text) VALUES (?1, ?2)")?;
        let mut fts = tx.prepare("INSERT INTO library_fts(rowid, text) VALUES (?1, ?2)")?;
        for id in 1..=CHUNKS {
            let text = chunk_text(&mut rng, &vocab, &zipf);
            let tokens: Vec<&str> = text.split(' ').map(|w| w.trim_end_matches('.')).collect();
            words += tokens.len();
            if id % (CHUNKS / QUERIES_PER_KIND) == 0 {
                // A 2-word phrase that exists in the corpus, starting at a content word.
                let i = (0..tokens.len() - 1)
                    .map(|_| rng.below(tokens.len() - 1))
                    .find(|&i| vocab[CONTENT_RANK..].iter().any(|v| v == tokens[i]))
                    .unwrap_or(0);
                phrases.push(format!("\"{} {}\"", tokens[i], tokens[i + 1]));
            }
            ins.execute(params![id as i64, text])?;
            fts.execute(params![id as i64, text])?;
        }
    }
    tx.commit()?;
    let fts_insert = t.elapsed();

    let mut pick = |lo: usize, hi: usize, k: usize| -> Vec<String> {
        (0..k).map(|_| vocab[rng.range(lo, hi)].clone()).collect()
    };
    let rare = (0..QUERIES_PER_KIND)
        .map(|_| pick(RARE_RANK, VOCAB, 1).remove(0))
        .collect();
    let and = (0..QUERIES_PER_KIND)
        .map(|i| pick(CONTENT_RANK, 1_500, 2 + i % 2).join(" "))
        .collect();
    let prefix = (0..QUERIES_PER_KIND)
        .map(|_| {
            let w = pick(CONTENT_RANK, VOCAB, 1).remove(0);
            format!("{}*", w.chars().take(4).collect::<String>())
        })
        .collect();
    let mut sets: Vec<QuerySet> = vec![
        ("termo raro".into(), rare),
        ("E implícito, 2–3 termos".into(), and),
        ("frase de 2 palavras".into(), phrases),
        ("prefixo de 4 letras".into(), prefix),
    ];
    for term in COMMON_TERMS {
        sets.push((
            format!("termo comum `{term}`"),
            vec![term.to_string(); COMMON_REPS],
        ));
    }

    let text_mib = db_mib(&conn, &path)?;

    // What the interface runs, and the broad-query guard, on the SRS §5 table.
    fts_variant(&conn, &sets, &mut rows, "library_fts", "")?;

    let mut fts_builds = Vec::new();
    if args.iter().any(|a| a == "--fts-variants") {
        for (table, option, label) in [
            ("library_fts_pfx", "prefix='3 4'", "prefix='3 4'"),
            ("library_fts_col", "detail=column", "detail=column"),
        ] {
            let before = db_mib(&conn, &path)?;
            let t = Instant::now();
            conn.execute_batch(&format!(
                "CREATE VIRTUAL TABLE {table} USING fts5(text, content='library_chunks', content_rowid='id', tokenize='unicode61 remove_diacritics 2', {option});
                 INSERT INTO {table}({table}) VALUES ('rebuild');"
            ))?;
            fts_builds.push((table, t.elapsed(), db_mib(&conn, &path)? - before));
            // detail=column has no positions: phrase queries are not available.
            let usable: Vec<QuerySet> = sets
                .iter()
                .filter(|(_, qs)| table != "library_fts_col" || !qs[0].starts_with('"'))
                .cloned()
                .collect();
            fts_variant(&conn, &usable, &mut rows, table, &format!("{label}, "))?;
        }
    }

    // --- sqlite-vec ---
    let t = Instant::now();
    let tx = conn.transaction()?;
    {
        let mut ins = tx.prepare("INSERT INTO library_vec(chunk_id, embedding) VALUES (?1, ?2)")?;
        for id in 1..=CHUNKS as i64 {
            ins.execute(params![id, vector(&mut rng)])?;
        }
    }
    tx.commit()?;
    let vec_insert = t.elapsed();

    let vq: Vec<Vec<u8>> = (0..VEC_QUERIES).map(|_| vector(&mut rng)).collect();
    vec_bench(
        &conn,
        &vq,
        &mut rows,
        &format!("vec0 float[768] top-10, {CHUNKS} chunks"),
        "SELECT chunk_id, distance FROM library_vec WHERE embedding MATCH ?1 AND k = 10",
    )?;

    let mut quant_insert = Vec::new();
    if quantized {
        for (name, col, f) in [
            (
                "library_vec_i8",
                "int8[768]",
                "vec_quantize_int8(embedding, 'unit')",
            ),
            (
                "library_vec_bit",
                "bit[768]",
                "vec_quantize_binary(embedding)",
            ),
        ] {
            let t = Instant::now();
            conn.execute_batch(&format!(
                "CREATE VIRTUAL TABLE {name} USING vec0(chunk_id INTEGER PRIMARY KEY, embedding {col});
                 INSERT INTO {name}(chunk_id, embedding) SELECT chunk_id, {f} FROM library_vec;"
            ))?;
            quant_insert.push((name, t.elapsed()));
            let qf = f.replace("embedding", "?1");
            vec_bench(
                &conn,
                &vq,
                &mut rows,
                &format!("vec0 {col} top-10, {CHUNKS} chunks"),
                &format!(
                    "SELECT chunk_id, distance FROM {name} WHERE embedding MATCH {qf} AND k = 10"
                ),
            )?;
        }
    }

    let size_mb = db_mib(&conn, &path)?;
    drop(conn);

    println!(
        "\nCorpus: {CHUNKS} pedaços, {words} palavras (média {}), vocabulário {VOCAB} termos, Zipf s={ZIPF_S}",
        words / CHUNKS
    );
    println!("\n| Busca | p50 (ms) | p95 (ms) | máx (ms) |\n|---|---|---|---|");
    for (label, p50, p95, max) in &rows {
        println!("| {label} | {p50:.2} | {p95:.2} | {max:.2} |");
    }
    println!("\n| Inserção | tempo (s) |\n|---|---|");
    println!(
        "| {CHUNKS} pedaços (tabela + FTS5), 1 transação | {:.2} |",
        fts_insert.as_secs_f64()
    );
    println!(
        "| {CHUNKS} vetores float[768], 1 transação | {:.2} |",
        vec_insert.as_secs_f64()
    );
    for (table, d, mib) in fts_builds {
        println!(
            "| {table} (rebuild, +{mib:.1} MiB) | {:.2} |",
            d.as_secs_f64()
        );
    }
    for (name, d) in quant_insert {
        println!("| {name} (a partir do float) | {:.2} |", d.as_secs_f64());
    }
    println!(
        "\nArquivo após checkpoint: {text_mib:.1} MiB só texto + FTS5; {size_mb:.1} MiB no fim"
    );
    Ok(())
}
