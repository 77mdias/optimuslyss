//! Spike S-05 benchmark: FTS5 (10k docs) and sqlite-vec (50k x 768) search latency.
//!
//! cargo run --release -p oly-store --example s05_bench [-- <dir>] [--quantized]
//!
//! Synthetic corpus with a fixed seed; prints a Markdown table.

use std::time::{Duration, Instant};

use oly_store::rusqlite::params;

const SEED: u64 = 0x05_5EED;
const DOCS: usize = 10_000;
const CHUNKS: usize = 50_000;
const DIMS: usize = 768;
const TEXT_QUERIES: usize = 300;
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
    /// Skewed pick: low indexes are frequent, high indexes are rare (Zipf-like).
    fn skewed(&mut self, n: usize) -> usize {
        (self.unit().powi(3) * n as f64) as usize
    }
    fn gauss(&mut self) -> f32 {
        let (u1, u2) = (self.unit().max(1e-12), self.unit());
        ((-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()) as f32
    }
}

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

fn doc_text(rng: &mut Rng) -> String {
    let n = 120 + rng.below(200);
    let mut s = String::with_capacity(n * 8);
    for i in 0..n {
        if i > 0 {
            s.push(if rng.below(12) == 0 { '.' } else { ' ' });
            if s.ends_with('.') {
                s.push(' ');
            }
        }
        s.push_str(WORDS[rng.skewed(WORDS.len())]);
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

fn vec_bench(
    conn: &oly_store::rusqlite::Connection,
    vq: &[Vec<u8>],
    rows: &mut Vec<Row>,
    label: &str,
    sql: &str,
) -> oly_store::rusqlite::Result<()> {
    let mut q = conn.prepare(sql)?;
    let mut run = |v: &[u8]| -> oly_store::rusqlite::Result<usize> {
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
    let mut rows: Vec<Row> = Vec::new();

    // --- FTS5 ---
    let t = Instant::now();
    let tx = conn.transaction()?;
    {
        let mut ins = tx.prepare("INSERT INTO library_chunks(id, text) VALUES (?1, ?2)")?;
        let mut fts = tx.prepare("INSERT INTO library_fts(rowid, text) VALUES (?1, ?2)")?;
        for id in 1..=DOCS as i64 {
            let text = doc_text(&mut rng);
            ins.execute(params![id, text])?;
            fts.execute(params![id, text])?;
        }
    }
    tx.commit()?;
    let fts_insert = t.elapsed();

    let mut q = conn.prepare(
        "SELECT rowid, snippet(library_fts, 0, '[', ']', '…', 12) FROM library_fts
         WHERE library_fts MATCH ?1 ORDER BY rank LIMIT 20",
    )?;
    let queries: Vec<String> = (0..TEXT_QUERIES)
        .map(|i| {
            let terms: Vec<&str> = (0..1 + i % 3)
                .map(|_| WORDS[rng.below(WORDS.len())])
                .collect();
            match i % 4 {
                0 => format!("\"{}\"", terms.join(" ")), // phrase
                1 => format!("{}*", terms[0].chars().take(4).collect::<String>()), // prefix
                _ => terms.join(" "),                    // implicit AND
            }
        })
        .collect();
    let run_text =
        |q: &mut oly_store::rusqlite::Statement, s: &str| -> oly_store::rusqlite::Result<usize> {
            q.query_map([s], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
                .try_fold(0, |n, r| r.map(|_| n + 1))
        };
    for s in queries.iter().take(20) {
        run_text(&mut q, s)?; // warm-up
    }
    let mut times = Vec::with_capacity(TEXT_QUERIES);
    let mut hits = 0;
    for s in &queries {
        let t = Instant::now();
        hits += run_text(&mut q, s)?;
        times.push(t.elapsed());
    }
    drop(q);
    let (p50, p95, max) = stats(times);
    rows.push((
        format!("FTS5 top-20 + snippet, {DOCS} docs ({hits} hits)"),
        p50,
        p95,
        max,
    ));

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

    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    let size_mb = std::fs::metadata(&path)?.len() as f64 / 1_048_576.0;
    drop(conn);

    println!("\n| Busca | p50 (ms) | p95 (ms) | máx (ms) |\n|---|---|---|---|");
    for (label, p50, p95, max) in &rows {
        println!("| {label} | {p50:.2} | {p95:.2} | {max:.2} |");
    }
    println!("\n| Inserção | tempo (s) |\n|---|---|");
    println!(
        "| {DOCS} docs (tabela + FTS5), 1 transação | {:.2} |",
        fts_insert.as_secs_f64()
    );
    println!(
        "| {CHUNKS} vetores float[768], 1 transação | {:.2} |",
        vec_insert.as_secs_f64()
    );
    for (name, d) in quant_insert {
        println!("| {name} (a partir do float) | {:.2} |", d.as_secs_f64());
    }
    println!("\nArquivo após checkpoint: {size_mb:.1} MiB");
    Ok(())
}
