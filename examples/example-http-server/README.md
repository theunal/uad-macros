# example-http-server

`uad` 0.4'ün tüm özelliklerini tek bir çalışan Axum sunucusunda gösteren örnek
proje. Tek framework bağımlılığı `uad`'dır: routing, authorization ve validation
runtime'ı `uad` crate'inden gelir; bu proje yalnızca uygulamaya ait
`state::AppState`, `domain::permission::Permission` ve `CurrentUser` tiplerini
tanımlar ve `main` içinde `uad::routing::build_router` çağırır.

## Çalıştırma

```sh
cd examples/example-http-server
cargo run
```

Sunucu `127.0.0.1:3000` adresinde dinler (`PORT` ile değiştirilebilir) ve
başlangıçta kayıtlı bütün rotaları listeler.

Demo token'ları (header: `Authorization: Bearer <token>`):

| Token | İzinler | admin |
|---|---|---|
| `admin` | UserRead, UserWrite, AdminAccess | evet |
| `editor` | UserRead, UserWrite | hayır |
| `viewer` | UserRead | hayır |

Token yoksa veya geçersizse `401` döner.

## Özellikler ve rotalar

### Route macro'ları

| Method | Yol | Not |
|---|---|---|
| GET | `/` | Öneksiz `#[controller]` içinde çıplak `#[get]`, `#[public]` |
| GET | `/ping` | Bağımsız `#[get]`, `#[public]` |
| OPTIONS | `/ping` | Aynı yol farklı method, `#[options]` |
| HEAD | `/head-check` | `#[head]` |
| POST | `/echo?tag=x` | `#[validator]` + `#[public]` |
| GET | `/api/users` | Controller öneki, çıplak `#[get]` |
| GET | `/api/users/{id}` | Path parametresi |
| POST | `/api/users` | Controller + route `#[authorize]` (AND) |
| PUT / PATCH / DELETE | `/api/users/{id}` | `#[put]`, `#[patch]`, `#[delete]` |
| GET | `/api/users/me` | `#[skip_authorize]` |
| GET | `/api/users/health` | Controller içinde `#[public]` |
| GET | `/api/users/search` | Query |
| GET | `/api/users/checked` | Query üzerinde `#[validator]` |
| GET | `/api/admin` | İki controller `#[authorize]` (AND) |
| GET | `/api/admin/profile` | `#[skip_authorize]` (yalnızca auth) |
| GET | `/api/admin/audit` | `#[skip_authorize]` + kendi izni |
| GET | `/api/admin/status` | `#[public]` |
| GET | `/api/admin/qualified` | Tam nitelikli `crate::domain::permission::Permission::AdminAccess` |
| GET | `/api/catalog` | Düz iç modül, `/api/catalog` öneki |
| GET | `/api/catalog/{id}` | Path parametresi |
| GET | `/api/catalog/{id}/history` | Düz iç modülde `#[skip_authorize]` |
| GET | `/api/catalog/featured` | Düz modül içinde iç içe `#[controller]` |
| GET | `/api/catalog/featured/{id}` | Miras alınan izin + route `UserWrite` |
| GET | `/api/reports` | İç içe `#[controller]`, kendi middleware'i |
| POST | `/api/reports/export` | `#[authorize("any_listed_permission", ...)]` |
| GET | `/api/reports/summary` | `#[skip_authorize]` |
| GET | `/api/reports/open` | `#[public]` |
| GET | `/secure/ping` | Çıplak `#[authorize]` |
| GET | `/secure/and` | İki `#[authorize]` (politika + izin), biri macro üstünde |
| GET | `/secure/qualified` | Tam nitelikli izinler + kısa yazımla tekilleştirme |
| GET | `/secure/policy` | `"my_policy"` + izin listesi, politikaya özel 403 |
| GET | `/legacy` | Tek başına `#[middleware(auth)]` |
| GET | `/public/above` | `#[middleware(logging, rate_limit(30), cors)]` macro üstünde |
| GET | `/dedupe` | Yinelenen middleware tekilleşir |

### Middleware çeşitleri

- `auth` / `auth_middleware`: kimlik doğrulama (politika yok)
- `logging`: istek ve yanıtı stderr'e yazar
- `rate_limit(N)`: rota için dakikada `N` istek; aşınca `429`
- `cors`: `tower-http` paketinin `CorsLayer::permissive()` katmanını ekler.
  CORS preflight (`OPTIONS` + `Access-Control-Request-Method`) isteğini katman
  kendisi yanıtlar; tarayıcı başka bir origin'den istek atabilir.

### `#[authorize]` biçimleri

```rust
#[authorize]                                     // yalnızca kimlik doğrulama
#[authorize("my_policy")]                        // adlandırılmış politika
#[authorize(Permission::UserRead)]               // varsayılan politika + izin
#[authorize("my_policy", Permission::UserRead)]  // adlandırılmış politika + izin
```

- Çıplak `#[authorize]` politika çalıştırmaz.
- Adlandırılmış politika varsayılan politikanın yerine geçer.
- Birden çok `#[authorize]` AND ile birleşir; controller attribute'ları route
  attribute'larından önce gelir.
- Tanımsız politika adı router kurulurken panic eder.

Örnek politikalar (`src/auth.rs`):

| Politika | Kural | Kendi 403 yanıtı |
|---|---|---|
| varsayılan | Listelenen tüm izinler (`Policy::require_all`) | yok |
| `"admin_only"` | `user.is_admin` | yok (global `yetkiniz yok`) |
| `"my_policy"` | admin veya listelenen tüm izinler | `my_policy: yetkiniz yok` |
| `"any_listed_permission"` | Listelenen izinlerden en az biri | `listelenen izinlerden biri gerekli` |

### `#[validator]` biçimleri

- `#[validator(FilterValidator, query)]`: tek validator, tek parametre
- `#[validator(EchoValidator, body, query)]`: tek validator, iki parametre
- `#[validator((UserNameValidator, body), (NoBlockedNameValidator, body))]`: gruplu kontroller
- `#[validator(UserNameValidator, body, (NoBlockedNameValidator, body))]`: ilk kontrol çıplak, sonraki parantezli
- Üst üste `#[validator]` attribute'ları: `PUT /api/users/{id}`

Doğrulama hatası `AppError` üzerinden `400` ve `{"error": "..."}` döner.

## curl örnekleri

```sh
# Herkese açık
curl http://127.0.0.1:3000/ping
curl -X POST 'http://127.0.0.1:3000/echo?tag=demo' \
  -H 'content-type: application/json' -d '{"name":"ada"}'

# Token yok -> 401
curl http://127.0.0.1:3000/api/users

# viewer: listeleme OK, oluşturma 403 (UserWrite yok)
curl http://127.0.0.1:3000/api/users -H 'Authorization: Bearer viewer'
curl -X POST http://127.0.0.1:3000/api/users \
  -H 'Authorization: Bearer viewer' -H 'content-type: application/json' \
  -d '{"name":"cem"}'

# editor: oluşturma OK; doğrulama hatası 400
curl -X POST http://127.0.0.1:3000/api/users \
  -H 'Authorization: Bearer editor' -H 'content-type: application/json' \
  -d '{"name":"cem"}'
curl -X POST http://127.0.0.1:3000/api/users \
  -H 'Authorization: Bearer editor' -H 'content-type: application/json' \
  -d '{"name":"blocked"}'

# skip_authorize: viewer yalnızca auth ile /me
curl http://127.0.0.1:3000/api/users/me -H 'Authorization: Bearer viewer'

# admin_only + AdminAccess
curl http://127.0.0.1:3000/api/admin -H 'Authorization: Bearer admin'
curl http://127.0.0.1:3000/api/admin -H 'Authorization: Bearer editor'

# skip_authorize: herhangi bir oturum yeterli
curl http://127.0.0.1:3000/api/admin/profile -H 'Authorization: Bearer viewer'

# my_policy kendi 403 mesajını döner (viewer UserRead iznine sahip -> geçer)
curl http://127.0.0.1:3000/secure/policy -H 'Authorization: Bearer viewer'

# Adlandırılmış politika + liste: editor UserWrite izniyle geçer
curl -X POST http://127.0.0.1:3000/api/reports/export \
  -H 'Authorization: Bearer editor'

# public
curl http://127.0.0.1:3000/api/admin/status

# CORS preflight -> 200, Access-Control-Allow-* başlıklarıyla
curl -i -X OPTIONS http://127.0.0.1:3000/api/users \
  -H 'Origin: https://example.com' \
  -H 'Access-Control-Request-Method: GET' \
  -H 'Access-Control-Request-Headers: authorization'
```
