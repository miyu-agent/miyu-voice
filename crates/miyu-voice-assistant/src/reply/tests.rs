use voice_engine::Splitter;

/// 一段段喂，交回每一段喂完以后交出来的句子（没有的是空的）。
fn feed(pieces: &[&str]) -> (Splitter, Vec<Vec<String>>) {
    let mut splitter = Splitter::default();
    let out = pieces.iter().map(|piece| splitter.push(piece)).collect();
    (splitter, out)
}

#[test]
fn whole_sentences_go_out_as_soon_as_they_end() {
    let (mut splitter, out) = feed(&["好的，", "三点开会。明天", "见！"]);
    assert!(out[0].is_empty());
    assert_eq!(out[1], ["好的，三点开会。"]);
    // 原来「见！」一到就交；现在等后面的字或者一轮结束。
    assert!(out[2].is_empty());
    assert_eq!(splitter.finish(), ["明天见！"]);
}

#[test]
fn english_needs_a_space_after_the_stop() {
    let (mut splitter, out) = feed(&["Version 2.5 is out", ". Try it", " now"]);
    assert!(out[0].is_empty(), "2.5 is not a sentence end");
    assert_eq!(
        out[1],
        ["Version 2.5 is out."],
        "a stop followed by a space ends the sentence"
    );
    assert!(out[2].is_empty());
    assert_eq!(splitter.finish(), ["Try it now"]);
}

/// 引擎和原来不同的一处：合上的代码块自己交成一句，后面的字另起一句（原来连着后面那句一起交）。施工 LV-72：头一行以后的每一行
/// 等整行来了才切（来源行要整行才认得），所以最后一段前面多了一个换行。
#[test]
fn code_blocks_are_not_cut_in_half() {
    let (_, out) = feed(&[
        "改成这样：\n```\nlet a = 1;\n",
        "a.max(2);\n",
        "```\n就好了。",
        "\n嗯",
    ]);
    assert_eq!(out[0], ["改成这样："], "{out:?}");
    assert!(out[1].is_empty(), "inside the fence");
    assert_eq!(out[2], ["```\nlet a = 1;\na.max(2);\n```"], "{out:?}");
    assert_eq!(out[3], ["就好了。"]);
}

/// 一段段喂完、一轮结束，交出来的全部句子。
fn all(pieces: &[&str]) -> Vec<String> {
    let (mut splitter, out) = feed(pieces);
    let mut all: Vec<String> = out.into_iter().flatten().collect();
    all.extend(splitter.finish());
    all
}

/// 四个反引号开的围栏照 `CommonMark` 认（审计 #124）：一行只认一次，关的要同一种字符、不少于开的个数；里面的三个反引号是代码。
#[test]
fn longer_fences_and_tildes_are_not_cut() {
    let out = all(&[
        "看这段：\n````md\n```\n",
        "a.\nb.\n```\n",
        "````\n好了。",
        "\n~~~\nx。\n",
        "~~~\n完。",
    ]);
    assert_eq!(
        out,
        [
            "看这段：",
            "````md\n```\na.\nb.\n```\n````",
            "好了。",
            "~~~\nx。\n~~~",
            "完。"
        ],
        "fences come out whole"
    );
}

/// 多行的表格一起交出去（审计 #124）：一行一行交，每行单看不是表格，竖线被念出来。
#[test]
fn tables_go_out_whole() {
    let out = all(&[
        "结果如下：\n| a | b |\n",
        "|---|---|\n| 好。 | 2 |\n",
        "\n就这些。",
    ]);
    assert_eq!(out[0], "结果如下：");
    let table = out.iter().find(|piece| piece.contains("| a | b |"));
    assert!(
        table.is_some_and(|table| table.contains("|---|---|") && table.contains("| 好。 | 2 |")),
        "the table goes out whole: {out:?}"
    );
    assert_eq!(out.last().map(String::as_str), Some("就这些。"));
}
