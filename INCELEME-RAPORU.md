# uad-macros İnceleme Raporu

**Tarih:** 2026-12-23  
**Proje:** `uad-macros` v0.1.2 (Rust edition 2024, MSRV 1.99.1)

## 1. Genel Değerlendirme

`uad-macros`, `uad-server` için yazılmış bir procedural macro crate'idir (`proc-macro = true`). Kendi runtime kodu yoktur; `syn`, `quote` ve `proc-macro2` kullanarak route kaydı, controller önekleme, middleware/yetki marker'ları ve request validator enjeksiyonu üretir.

Kod tabanı temiz, modüler ve README ile büyük ölçüde tutarlıdır. Belirgin bir hata bulunmamıştır. Test kapsamı özellikle yol normalizasyonu ve route entegrasyonu tarafında iyi; ancak derleme hataları (UI/negatif testler) ve validator pattern çözümlemesi tarafında boşluklar vardır.

### Doğrulama Sonuçları

| Kontrol | Sonuç |
|---|---|
| `cargo test --lib --test routes --test head --test validator --test conflicts` | 87 test geçti (31 birim + 35 route + 3 head + 16 validator + 2 conflicts) |
| `cargo fmt --all --check` | Temiz |
| `cargo clippy --all-targets -- -D warnings` | Temiz |
| `cargo test --test ui` | 25 fixture'ın tamamı geçti (yerel toolchain 1.100.1; CI 1.99.1'e sabit) |

## 2. Mimari

| Dosya | Sorumluluk |
|---|---|
| `src/lib.rs` | `get`/`post`/`put`/`delete`/`patch`/`head`/`options`, `controller`, `middleware`, `authorize`, `public`, `validator` giriş noktaları |
| `src/router/common.rs` | Yol normalizasyonu (`normalize_route_path`, `join_paths`), `route_shape` ile çakışma anahtarı, `MiddlewareKind`, middleware listesi/argüman parse'ı, `relocate_below_owner` |
| `src/router/route.rs` | Route macro genişlemesi: path parse, marker tüketme, auth/authorize/`CurrentUser` doğrulamaları, `MethodRouter` fonksiyonu ve `inventory::submit!` kaydı |
| `src/router/controller.rs` | Modül öneki, bare route eşleme, çakışma tespiti, controller seviyesi middleware/authorize dağıtımı |
| `src/router/middleware.rs`, `authorize.rs` | Argüman doğrulama ve erken genişleme durumunda marker'ı aşağı taşıma |
| `src/validator/mod.rs` | `#[validator(Validator, param)]` ile fonksiyon gövdesinin başına `validate_entity` çağrısı enjekte etme |
| `src/tests/` | 35 route, 3 head, 16 validator, 31 birim testi, 2 conflicts testi ve 25 trybuild UI fixture'ı |

### Genişleme Akışı

1. `#[controller("/users")]` içindeki `#[get("...")]` yollarına önek eklenir; `#[get]`, `#[get("")]` ve `#[get("/")]` prefix'e eşlenir.
2. Controller seviyesi `#[middleware(auth)]` ve `#[authorize(...)]`, `#[public]` olmayan rotalara kopyalanır; tekrarlar ayıklanır.
3. Route macro'su `RouteRegistrar` kaydını (`method`, `path`, `method_router_fn`, `middlewares`, `required_permissions`, `public`) `inventory`'ye yazar; server tarafı bunları okuyup Axum router'ını kurar.
4. Attribute'lar yukarıdan aşağı genişlediği için üstte yazılan marker'lar `relocate_below_owner` ile sahibinin altına taşınır (thread-local yan kanal kullanılmaz).

### Yapılan Doğrulamalar

- Aynı handler'da iki route macro'su
- Controller içinde aynı method + normalize edilmiş path (parametre adları yok sayılır, `#[cfg]` ile ayrılmış varyantlar hariç)
- `#[authorize]` var ama auth yok
- Handler `CurrentUser` çıkarıyor ama auth yok
- `#[public]` + `#[middleware(auth)]` birlikte
- Bilinmeyen middleware adı, geçersiz `Permission::Variant` yolu, bilinmeyen validator parametresi
- Inline olmayan modüle `#[controller]`

### Dikkat Çeken Noktalar

- Çakışma kontrolü yalnızca tek bir `#[controller]` içinde yapılıyor; farklı controller'lar veya bağımsız handler'lar arasındaki çakışma Axum'a kalıyor.
- Farklı ve aynı anda doğru olabilecek `#[cfg]` setleriyle yazılmış iki route (ör. `#[cfg(feature = "a")]` ve `#[cfg(feature = "b")]`) çakışma sayılmıyor; bu temkinli bir tercih.
- `CurrentUser` tespiti tip token'larında ident taramasıyla yapılıyor; `CurrentUserDto` gibi farklı isimlere takılmıyor, ancak tip içinde geçen herhangi bir `CurrentUser` ident'ini yakalıyor.
- Controller seviyesinde `#[authorize]` bulunması, modülde hiç route olmasa veya tüm rotalar `#[public]` olsa bile auth zorunluluğu getiriyor.

## 3. Eksik Testler

### 3.1 UI / Derleme Hatası Testleri (`src/tests/ui/`)

**Durum: Tamamlandı.** Aşağıdaki 9 yeni fixture eklendi (özellik #2 ile 2 fixture daha eklendi; güncel toplam 24):

| Fixture | Kapsadığı durum |
|---|---|
| `controller_non_inline_module.rs` | `#[controller]`'ın inline olmayan modülde kullanımı (`mod foo;`) |
| `public_on_module.rs` | Modül üzerinde `#[public]` kullanımı (hem tek başına hem `#[controller]` ile) |
| `middleware_invalid_arguments.rs` | Boş `#[middleware]` ve virgülsüz middleware listesi (`#[middleware(auth auth)]`) |
| `authorize_invalid_paths.rs` | `Permission` (tek segment), tam nitelikli ama varyantsız `Permission`, fazla segment ve `Permission::` |
| `controller_invalid_route_argument.rs` | Controller içinde geçersiz route argümanı (`#[get(42)]`) |
| `controller_two_route_macros.rs` | Controller içinde aynı fonksiyonda iki route macro'su |
| `current_user_without_auth_standalone.rs` | Auth olmadan `CurrentUser` çıkaran bağımsız handler |
| `validator_invalid_arguments.rs` | Geçersiz validator path'i, geçersiz parametre adı ve boş argümanlar |
| `controller_authorize_edge_cases.rs` | Controller seviyesinde `#[authorize]` varken boş modül veya yalnızca `#[public]` rotalar |

`cargo test --test ui` ile 25 fixture'ın tamamı geçmektedir (tüm `.stderr` snapshot'ları include edildi). Özellik #4 ile `skip_authorize_misuse.rs` eklendi.

### 3.2 Birim Testleri (`src/router/common.rs`, `src/router/authorize.rs`)

**Durum: Tamamlandı.** `relocate_below_owner` mantığı test edilebilirlik için `relocate_below_owner_item` yardımcısına ayrıldı ve aşağıdaki 12 yeni birim testi eklendi (3.4, özellik #2 ve özellik #3 eklemeleriyle güncel toplam 28 birim testi):

- `relocate_below_owner_item`:
  - `#[middleware(auth)]` ve `#[public]` marker'larının route macro'sunun altına taşınması
  - `#[authorize(...)]` marker'ının modüldeki `#[controller]` altına taşınması
  - Sahipsiz marker hataları: route'suz fonksiyon, controller'sız modül, modülde `#[public]`, struct üzerinde `#[authorize]`
- `parse_permission_paths`:
  - Trailing comma ile parse ve sıranın korunması
  - Tekrarlı varyantların çağırana (dedupe için) olduğu gibi dönmesi
  - Boş liste reddi
  - `Permission`, `Role::Admin`, `Role::Permission`, fazla segment ve `Permission::` reddi; tam nitelikli `...::Permission::Variant` yollarının kabulü ve `permission_variant` ile son segmentin çıkarılması (özellik #3)
- `route_shape`: wildcard formları (`{*rest}`, `*path`, `{*}`, `*`), `:id` ile wildcard ayrımı
- `normalize_route_path`: boş/whitespace, `/`, `///`, `//users//`, karışık slash ve trailing slash durumları
- `join_paths`: boş prefix + trailing slash, `/api/` + `//{id}`, whitespace'li route path'i
- `MiddlewareKind::to_tokens`: `Auth` ve `Authorize` için `crate::routing::MiddlewareKind::...` çıktısı

### 3.3 Route / Controller Davranış Testleri (`src/tests/routes.rs`, `src/tests/head.rs`)

**Durum: Tamamlandı.** Aşağıdaki 6 yeni entegrasyon testi eklendi:

- `controller_duplicate_middleware_attributes_are_deduplicated` — controller'da `#[middleware(auth)]` ve `#[middleware(auth_middleware)]` birlikte yazıldığında tek `Auth` üretilmesi
- `multiple_controller_authorize_attributes_merge_in_order` — birden fazla controller `#[authorize]` attribute'unun sıra korunarak birleşmesi, tekilleştirilmesi ve route seviyesi izinlerin sona eklenmesi
- `controller_prefix_forms_are_normalized` — `"/"`, `"   "`, `"/api/"` prefix'leri ve bare route'ların doğru yola eşlenmesi
- `trailing_slash_is_a_distinct_route_from_no_slash` — `/distinct/` ve `/distinct` rotalarının uçtan uca ayrı kayıt ve eşleşme davranışı
- `empty_controller_registers_no_routes` — boş `#[controller("/empty")] mod empty {}` derlenmesi ve hiç route kaydetmemesi
- `head_routes_reject_other_methods` — `#[head]` rotalarına `GET` isteğinin `405 Method Not Allowed` döndürmesi

### 3.4 Validator Testleri (`src/tests/validator.rs`, `src/validator/mod.rs`)

**Durum: Tamamlandı.** Aşağıdaki testler eklendi:

- `src/tests/validator.rs` (9 yeni entegrasyon testi):
  - Struct pattern: `State(AppState { db, .. })`
  - Tuple pattern: `(first, second)`
  - Slice pattern: `[first, _]`
  - Parenthesized pattern: `(value)`
  - Subpattern: `whole @ NewUser { .. }`
  - Reference pattern: `&score` (Copy bir değerle)
  - Aynı handler'da birden fazla `#[validator]` attribute'u (`NewUserValidator` + `NoBlockedNameValidator`)
  - `#[validator]` + `#[get]` route macro birlikte kullanımı (route kaydı ve doğrulama davranışı)
  - Generic validator path'i (`std::marker::PhantomData<NewUser>`)
- `src/validator/mod.rs` (4 yeni birim testi):
  - `collect_bindings`: TupleStruct (`Json(body)`), Struct (`AppState { db, .. }`), Tuple, Slice (`..` dahil)
  - `collect_bindings`: Reference, Paren, subpattern (`whole @ (a, b)`) ve wildcard `_`'nin yok sayılması
  - `collect_bindings`: `Pat::Type` dalı (`PatType` üzerinden)
  - `ensure_param_exists`: `available` listesinin yalnızca adlandırılmış bağlamaları içermesi, `_` wildcard'ının listeye girmemesi ve adlandırılmış parametresi olmayan fonksiyon mesajı

**Kod düzeltmesi:** Generic validator yolu (`Validator<T>`) ifade konumunda `Validator::<T>` turbofish biçimine çevrilmesi için `validator_expression` yardımcısı eklendi; aksi halde üretilen kod derlenmiyordu.

## 4. Geliştirilebilir Özellikler

Öncelik sırasına göre:

1. **`RouteRegistrar`'a HTTP method eklemek — Tamamlandı**
   - `RouteRegistrar` sözleşmesine `method: &'static str` alanı eklendi; route macro'su ürettiği `inventory` kaydına `method: "GET"`, `"POST"`, `"HEAD"` gibi büyük harfli HTTP method'unu yazıyor (`src/router/route.rs`).
   - `src/tests/support/app.rs` içindeki stand-in `RouteRegistrar` güncellendi.
   - `src/tests/routes.rs` içindeki `PROBE_METHODS` ve altı methodu sırayla deneyen probe mantığı kaldırıldı; `resolve` artık yalnızca kayıttaki `method` ile tek istek atıyor.
   - `src/tests/head.rs` doğrudan `method == "HEAD"` metadata'sını doğruluyor; tüm route testleri method'u kayıttan okuyarak hem metadata'yı hem gerçek `MethodRouter` davranışını doğruluyor.
   - `README.md` sözleşme tablosu, genişleme örneği ve eski "method saklanmıyor" limitasyonu güncellendi.

2. **Çoklu middleware ve yeni middleware türleri — Tamamlandı**
   - `parse_middleware_list` / `parse_middleware_attr` ile `#[middleware(auth, logging, rate_limit(100), cors)]` gibi virgülle ayrılmış listeler ve son virgül destekleniyor; sıra korunuyor, aynı kayıt tekilleştiriliyor.
   - Parametreli middleware: `#[middleware(rate_limit(100))]` bir `u32` argümanı alıyor; eksik/çoklu/geçersiz argüman ve argümansız türlere argüman verilmesi derleme hatası.
   - `MiddlewareKind`'a `Logging`, `RateLimit(u32)` ve `Cors` eklendi; `from_path`/`middleware_kind_from_meta`, `to_tokens` ve controller'a kopyalama için `to_attr_tokens` güncellendi.
   - Route macro'su birden fazla `#[middleware]` attribute'unu ve tek attribute içindeki listeyi tüketiyor; `#[public]` + açık `auth` çakışması listedeki `auth` için de geçerli. Controller seviyesi listeler önce uygulanıyor, route tekrarları ilk geçtiği yerde kalarak ayıklanıyor; controller `#[authorize]` auth kontrolü liste içinden `Auth`'u buluyor.
   - `src/tests/support/app.rs` stand-in `MiddlewareKind` yeni varyantlarla güncellendi; `README.md` sözleşmesi (`MiddlewareKind::{Auth, Authorize, Logging, RateLimit(u32), Cors}`) ve server layer gereksinimleri belgelendi.
   - Testler: 3 yeni birim testi (`parse_middleware_list`, argüman hataları, `to_attr_tokens` round-trip), 5 yeni route entegrasyon testi ve 2 yeni UI fixture'ı (`middleware_invalid_parameters.rs`, `middleware_unknown_name.rs`); mevcut middleware UI fixture/snapshot'ları yeni sözdizimine göre güncellendi.

3. **Tam nitelikli `Permission` yolu desteği — Tamamlandı**
   - `parse_permission_paths` artık son iki segmente bakıyor: sondan bir önceki segment `Permission`, son segment varyant adı olmalı. `Permission::UserRead`, `crate::domain::permission::Permission::UserRead` ve `domain::permission::Permission::UserWrite` kabul ediliyor; `use Permission` zorunluluğu kalktı.
   - `permission_variant` yardımcısı varyant adını çıkarıyor; route ve controller dedupe'u kısa/tam nitelikli yazımı aynı varyant olarak görüyor.
   - `RouteRegistrar.required_permissions` her zaman kanonik `crate::domain::permission::Permission::Variant` yolunu alıyor; orijinal (kısa veya tam nitelikli) yollar IDE navigasyon anchor'ında korunuyor.
   - Hata mesajı `paths ending in Permission::Variant` olarak güncellendi; `authorize_invalid_paths.rs` fixture/snapshot'ı tam nitelikli geçerli yolu artık hata saymayacak şekilde güncellendi.
   - Testler: 1 yeni birim testi (tam nitelikli parse + varyant çıkarımı), mevcut red testinin güncellenmesi, 2 yeni route entegrasyon testi (controller/route/standalone tam nitelikli kullanım ve kısa/tam nitelikli tekilleştirme).

4. **Daha granüler controller opt-out mekanizması — Tamamlandı**
   - `#[public]` hem middleware'i hem yetkileri kapatır. Buna ek olarak `#[skip_authorize]` marker'ı eklendi: route controller'ın `#[authorize(...)]` izinlerini devralmaz, ama controller `#[middleware(...)]` (auth dahil) katmanlarını korur.
   - Route seviyesi `#[authorize(...)]` bundan etkilenmez; route kendi iznini kullanmaya devam eder.
   - Marker route macro'sunun üstünde veya altında yazılabilir; üstteyse `relocate_below_owner` ile altına taşınır (`src/lib.rs`).
   - `#[controller]` marker'ı tüketir; bağımsız route'ta, modülde veya argümanla kullanımı derleme hatasıdır.
   - Testler: 1 yeni route entegrasyon testi (`skip_authorize_opts_out_of_controller_permissions_only`: izinleri kaldırma, middleware'i koruma, kendi iznini ekleme) ve 1 yeni UI fixture'ı (`skip_authorize_misuse.rs`: bağımsız route, argüman, controller modülü). `README.md` ilgili bölüm ve sınırlamalar güncellendi.

5. **Nested controller / nested inline modül desteği — Tamamlandı**
   - `src/router/controller.rs` yeniden düzenlendi: modül içeriği `process_items` / `process_submodule` / `process_fn` olarak özyineli işleniyor; çakışma haritası (`seen`) ve hatalar (`Ctx`) tüm katmanlar arasında paylaşılıyor.
   - Düz iç içe inline modül (`mod users { … }`): adı öneke eklenir (`/api/users`), controller middleware ve izinlerini devralır, çakışma kontrolüne katılır. Üç ve daha derin seviyeler aynı şekilde çalışır.
   - İç içe `#[controller("/posts")]`: öneki dış controller önekiyle birleştirilir (`/api/posts`) ve dış controller'ın middleware/izinleri iç controller'a controller seviyesi kural olarak eklenir; iç controller sonra normal şekilde genişler. `#[public]` ve `#[skip_authorize]` iç rotalarda çalışmaya devam eder.
   - Sınırlamalar: `mod name;` (harici dosya) alt modülleri yok sayılır; düz iç içe modül kendi `#[middleware]`/`#[authorize]` attribute'unu taşıyamaz; dış rota ile iç controller rotası arasındaki çakışma derleme zamanında yakalanmaz (iç controller kendi modülünü kontrol eder).
   - Testler: 1 yeni route entegrasyon testi (`nested_modules_and_controllers_inherit_prefix_middleware_and_permissions`: düz iç modül, üç seviyeli iç içe modül, `skip_authorize`, kendi iznini ekleme, iç controller önek birleştirme, `public`). `README.md` ilgili bölüm, örnek ve sınırlamalar güncellendi.

6. **Modüller arası route çakışma tespiti — Tamamlandı**
   - `RouteRegistrar` kayıtları taranıp anlamlı bir panic mesajı üretilir; bu tamamen crate içinde yapıldığı için `server/src/routing.rs` tarafında değişiklik gerekmez.
   - Her route macro'sunun ürettiği `__route_method_router_<fn>()` fonksiyonu, router kurulurken `inventory::iter::<crate::routing::RouteRegistrar>()` üzerinden tüm kayıtları tarar ve aynı `method` + `route_shape` değerine sahip ikinci bir kayıt varsa panic verir: `duplicate route GET /api/items/{id}: 2 registrations resolve to the same method and route shape (paths: /api/items/{id}, /api/items/{user_id}); handler `show` is one of them`.
   - Şekil karşılaştırması (`__uad_route_shape`) derleme zamanındaki `route_shape` mantığının üretilen koddaki kopyasıdır: parametre adları yok sayılır, trailing slash ayrımı korunur; yalnızca binary'ye derlenmiş (dolayısıyla cfg'e göre etkin) kayıtlar karşılaştırılır.
   - `#[cfg]` ile ayrılmış aynı controller içi kayıtlar derleme zamanında olduğu gibi çalışma zamanında da çakışmaz; farklı modüller, bağımsız handler'lar ve farklı controller'lar (iç içe controller'lar dahil) artık başlangıçta yakalanır.
   - Testler: yeni `src/tests/conflicts.rs` hedefi (`[[test]]` olarak `Cargo.toml`'a eklendi, CI'da stable test adımına dahil edildi): 2 test — farklı modüllerdeki ve farklı controller'lardaki çakışmalarda panic mesajının iki yolu, kayıt sayısını ve geçerli handler'ı içermesi; çakışmanın her iki tarafı için kontrol.
   - `README.md` sözleşme, çakışma kuralları ve test tablosu güncellendi.

7. **`#[validator]` esnekliği — Tamamlandı**
   - Tek validator birden fazla parametreye uygulanabilir: `#[validator(V, a, b)]`; kontroller yazıldığı sırayla çalışır, ilk hata erken döner.
   - Tek attribute içinde birden fazla validator/parametre çifti: `#[validator((A, x), (B, y))]` veya `(A, x, y)` gibi çok parametreli gruplar; ilk kontrol parantezsiz de yazılabilir (`#[validator(A, x, (B, y))]`). Her ek kontrol `(` ile başlar. Sondaki virgül kabul edilir.
   - Birden fazla `#[validator(...)]` attribute'unun üst üste yazılması resmi olarak desteklenir ve belgelenir; attribute'lar yukarıdan aşağı çalışır.
   - Hata dönüşümü: her kontrol için `return ::core::convert::Into::into(e)` üretilir; handler kendi hata tipini `From<ValidationError>` ile kullanabilir (ek macro seçeneği gerekmez).
   - Async validator desteklenmez: `validate_entity` ve `Validator` trait'i senkron; async kontroller handler gövdesinde yapılmalı. Bu README'de sınırlama olarak yazıldı.
   - `src/validator/mod.rs`: `ValidationAspectInput` artık `checks: Vec<(Path, Vec<Ident>)>` tutuyor; `parse_head` (parantezsiz ilk kontrol + tekrarlanan parametreler) ve `parse_group` (parantezli ek kontroller) ayrı yardımcılar. Mevcut hata mesajları (`invalid validator path`, `missing comma`, `invalid parameter name`, `unexpected tokens`) korundu.
   - Testler: 3 yeni birim testi (tek/çok parametreli parse, sıralı grup parse, bozuk girdi redleri) ve 3 yeni entegrasyon testi (tek validator iki parametre, tek attribute içinde iki validator ve sıra/hata, parantezli ilk kontrol). README validator bölümü ve test tablosu güncellendi.

8. **Test altyapısı iyileştirmesi — Tamamlandı**
   - `RouteRegistrar`'a `method` alanı eklendi; `resolve` fonksiyonundaki method probing daha önce kaldırılmıştı.
   - `src/tests/support/app.rs` içinde `routing::build_router()` eklendi (crate kökünden `crate::build_router()` olarak kullanılır): `server/src/routing.rs` başlangıç akışını taklit eder — her kayıt için `method_router_fn` çağrılır, kayıtlı middleware'ler ters bildirim sırasıyla uygulanır (`Auth` `CurrentUser` extension'ı ekler, `Authorize` extension yoksa `403` döner, `Logging`/`RateLimit`/`Cors` passthrough, `public` rotalar katman blokını atlar), aynı yolu paylaşan method router'ları birleştirilir ve `AppState` bağlanır.
   - `src/tests/routes.rs` `resolve` artık tek rota için sahte uygulama kurmuyor; istekleri `crate::build_router()` üzerinden gönderiyor (böylece yol birleştirme, katman sırası ve public bypass uçtan uca test ediliyor). `src/tests/head.rs` de yerel `app()` kopyası yerine paylaşılan router'ı kullanıyor; kopya kod kaldırıldı.
   - Yeni route testi (`shared_path_methods_merge_and_middleware_layers_apply`): `/nested/posts` üzerinde GET/POST birleştirmesi, auth+authorize katmanlarının sırayla çalışması ve `/users/health` public rotasının katmansız çalışması. `all_routes_merge_into_one_router_without_conflicts` paylaşılan router'ı kullanacak şekilde sadeleştirildi.
   - `README.md` test altyapısı bölümü ve test tablosu güncellendi.

## 5. Özet ve Öneriler

- **Tamamlanan:** 3.1–3.4 testleri ve Geliştirilebilir Özellikler #1–#8'in tamamı: #1 (`RouteRegistrar.method`), #2 (çoklu/parametreli middleware), #3 (tam nitelikli `Permission` yolu), #4 (`#[skip_authorize]`), #5 (iç içe inline modül ve controller), #6 (başlangıçta modüller arası çakışma tespiti), #7 (`#[validator]` esnekliği), #8 (server benzeri ortak test router'ı ve paylaşılan test altyapısı).
- **Kalan eksik testler:** Rapor kapsamındaki 3.1–3.4 başlıklarının tamamı tamamlandı.
- **Raporda kalan özellik yok.** Bilinen sınırlamalar README'de yazılı (ör. async validator yok, `mod name;` alt modülleri işlenmez).
- Kod tabanı temiz; `fmt`, `clippy`, 87 test ve 25 UI fixture'ı geçiyor.
