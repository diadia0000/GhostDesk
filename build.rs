fn main() {
    println!("cargo:rerun-if-changed=resources");
    // 圖示與預設背景都在資源檔裡，編譯失敗就直接中止，不要產出缺圖的執行檔。
    embed_resource::compile("resources/app.rc", embed_resource::NONE)
        .manifest_required()
        .expect("無法編譯 resources/app.rc");
}
