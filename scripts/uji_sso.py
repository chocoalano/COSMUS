#!/usr/bin/env python3
"""Uji COSMUS terhadap SSO-AUTH sungguhan, sekitar satu setengah menit.

Menyalakan salinan sementara SSO-AUTH dengan database, kunci, dan port sendiri, lalu menghapus semuanya. Server
dan database pengembangan yang sedang dipakai tidak disentuh.

Butuh: PostgreSQL lokal, `htpasswd`, dan SSO-AUTH yang sudah dikompilasi di ../SSO-AUTH.
"""
import http.cookiejar, json, os, pathlib, queue, re, secrets, shutil, signal, socket, subprocess, sys, tempfile
import threading, time, urllib.error, urllib.parse, urllib.request

# Ditambahkan python3 milik Xcode. Bila diteruskan ke cargo, semua pustaka C dikompilasi ulang.
for name in ("SDKROOT", "CPATH", "LIBRARY_PATH", "MANPATH"):
    os.environ.pop(name, None)
# Penghentian dari luar tetap menjalankan pembersihan.
signal.signal(signal.SIGTERM, lambda *_: sys.exit("dihentikan"))

COSMUS = pathlib.Path(__file__).resolve().parent.parent
SSO = COSMUS.parent / "SSO-AUTH"
SERVER = SSO / "target/debug/example-app"
DRIVER = COSMUS / "target/debug/examples/perangkat"
PG_USER = os.environ.get("PGUSER") or os.environ["USER"]
DB, PORT = f"cosmus_uji_sso_{os.getpid()}", int(os.environ.get("COSMUS_UJI_PORT", "8099"))
BASE, LOCK_LIMIT = f"http://127.0.0.1:{PORT}", 90
PASSWORD = secrets.token_hex(12)
PEOPLE = ["pemilik", "ani", "budi", "citra", "dodi", "eka"]
failures = []


def check(name, passed, detail=""):
    print(f"{'LULUS' if passed else 'GAGAL'}  {name}{'  · ' + detail if detail else ''}", flush=True)
    if not passed:
        failures.append(name)


def sql(text, database=DB):
    done = subprocess.run(["psql", "-h", "127.0.0.1", "-U", PG_USER, "-d", database, "-XAtq", "-v", "ON_ERROR_STOP=1",
                           "-c", text], capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(f"psql gagal: {done.stderr.strip()}")
    return done.stdout.strip()


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_):
        return None


class Browser:
    """Browser seseorang, dengan cookie yang bertahan antar aplikasi."""

    def __init__(self, person):
        self.person, self.jar = person, http.cookiejar.CookieJar()
        self.web = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect,
                                               urllib.request.HTTPCookieProcessor(self.jar))

    def send(self, url, form=None, method=None):
        data = None if form is None else json.dumps(form).encode()
        request = urllib.request.Request(url, data=data, method=method)
        if form is not None:
            token = next((c.value for c in self.jar if c.name == "XSRF-TOKEN"), "")
            request.add_header("X-XSRF-TOKEN", urllib.parse.unquote(token))
            request.add_header("Content-Type", "application/json")
        try:
            answer = self.web.open(request, timeout=10)
        except urllib.error.HTTPError as error:
            answer = error
        return answer.status, answer.headers.get("Location") or answer.headers.get("X-Inertia-Location")

    def follow(self, url, form=None, method=None):
        for _ in range(10):
            status, location = self.send(url, form, method)
            form = method = None
            if not location:
                return status, url
            url = urllib.parse.urljoin(url, location)
        raise SystemExit("terlalu banyak redirect")

    def visit(self, url):
        """Membuka alamat login aplikasi dan mengisi formulir ESAS bila diminta. Mengembalikan apakah diminta."""
        _, at = self.follow(url)
        if not at.endswith("/login"):
            return False
        self.follow(f"{BASE}/login", {"email": f"{self.person}@contoh.id", "password": PASSWORD})
        return True

    def change(self, path, form, method):
        """Tindakan di console. Berhasil berarti kembali ke halaman, bukan 4xx."""
        status, _ = self.send(BASE + path, form, method)
        if status not in (302, 303, 409):
            raise SystemExit(f"{method} {path} dijawab {status}")


class Device:
    """Satu laptop: proses COSMUS dengan folder data sendiri."""

    def __init__(self, work, name, client_id):
        self.name, self.env = name, dict(os.environ, COSMUS_DEV_DATA_DIR=str(work / f"data-{name}"),
                                         COSMUS_DEV_SSO_ISSUER=BASE, COSMUS_DEV_SSO_CLIENT_ID=client_id)
        self.start()

    def start(self):
        self.answers, self.events = queue.Queue(), []
        self.process = subprocess.Popen([DRIVER], env=self.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, text=True, bufsize=1)
        threading.Thread(target=self.read, args=(self.process, self.answers, self.events), daemon=True).start()

    @staticmethod
    def read(process, answers, events):
        for line in process.stdout:
            line = line.rstrip("\n")
            events.append((time.monotonic(), line)) if line.startswith("peristiwa") else answers.put(line)

    def ask(self, command):
        self.process.stdin.write(command + "\n")
        return self.answers.get(timeout=30)

    def sign_in(self, browser):
        url = self.ask("masuk").removeprefix("alamat ")
        asked = browser.visit(url)
        return asked, self.answers.get(timeout=30)

    def wait_for(self, pattern, since, limit):
        while time.monotonic() - since < limit:
            for at, line in list(self.events):
                if at >= since and re.search(pattern, line):
                    return at - since, line
            time.sleep(0.1)
        return None, self.events[-1][1] if self.events else "tidak ada peristiwa"

    def kill(self):
        self.process.kill()
        self.process.wait()

    def clean(self):
        self.kill()
        return subprocess.run([DRIVER, "bersihkan"], env=self.env, capture_output=True, text=True).stdout.strip()


def prepare(work):
    for folder in ("storage/logs", "storage/framework", "storage/app"):
        (work / folder).mkdir(parents=True)
    for folder in ("public", "resources"):
        (work / folder).symlink_to(SSO / folder)
    shutil.copytree(SSO / "bootstrap", work / "bootstrap")
    key = subprocess.run(["openssl", "rand", "-base64", "32"], capture_output=True, text=True, check=True).stdout.strip()
    database = f"postgres://{PG_USER}@127.0.0.1/{DB}"
    env = {
        "APP_NAME": "Uji", "APP_ENV": "local", "APP_KEY": f"base64:{key}", "APP_DEBUG": "false", "APP_URL": BASE,
        "SERVER_HOST": "127.0.0.1", "SERVER_PORT": PORT, "LOG_CHANNEL": "stderr", "LOG_LEVEL": "warn",
        "DB_CONNECTION": "postgres", "DATABASE_URL": database, "TENANCY_ADMIN_URL": database,
        "TENANCY_PREFIX": "cosmusuji", "TENANCY_SHARED_PASSWORD": secrets.token_hex(24),
        "SESSION_DRIVER": "database", "SESSION_TABLE": "sessions", "REDIS_URL": "redis://127.0.0.1:1",
        "CACHE_STORE": "database", "DB_CACHE_TABLE": "cache", "DB_CACHE_LOCK_TABLE": "cache_locks",
        "QUEUE_CONNECTION": "sync", "DB_QUEUE_TABLE": "jobs", "DB_QUEUE": "default",
        "DB_QUEUE_FAILED_TABLE": "failed_jobs", "BCRYPT_ROUNDS": 4, "BROADCAST_CONNECTION": "log",
        "MAIL_MAILER": "log", "SMS_SENDER": "log", "INERTIA_SSR": "false", "MFA_REQUIRED_FOR_ADMINS": "false",
    }
    (work / ".env").write_text("".join(f"{name}={value}\n" for name, value in env.items()))
    sql(f"CREATE DATABASE {DB}", "postgres")
    server(work, "migrate")
    hashed = subprocess.run(["htpasswd", "-nbB", "-C", "4", "u", PASSWORD], capture_output=True, text=True, check=True)
    hashed = hashed.stdout.strip().split(":", 1)[1]
    people = ",".join(f"('{p}','{p}@contoh.id',now(),'{hashed}',now(),now())" for p in PEOPLE)
    sql(f"""
        INSERT INTO users(name,email,email_verified_at,password,created_at,updated_at) VALUES {people};
        INSERT INTO tenants(name,slug,status,created_at,updated_at)
          VALUES('PT Satu','satu','active',now(),now()),('PT Dua','dua','active',now(),now());
        INSERT INTO memberships(tenant_id,user_id,email,role,status,created_at,updated_at)
          SELECT t.id,u.id,u.email,CASE u.name WHEN 'pemilik' THEN 'owner' ELSE 'member' END,'active',now(),now()
          FROM tenants t, users u;
        INSERT INTO business_apps(code,area,summary,category,requires,position,created_at,updated_at)
          VALUES('COSMUS','kerja','Uji','operasional','[]',98,now(),now())
          ON CONFLICT DO NOTHING;
        INSERT INTO tenant_applications(tenant_id,app_code,status,created_at,updated_at)
          SELECT id,'COSMUS','active',now(),now() FROM tenants;
        INSERT INTO permissions(name,guard_name,created_at,updated_at)
          SELECT n,'web',now(),now() FROM unnest(ARRAY['cosmus.access','cosmus.manage']) n
          WHERE NOT EXISTS (SELECT 1 FROM permissions WHERE name=n);
        INSERT INTO roles(name,guard_name,created_at,updated_at)
          SELECT n,'web',now(),now() FROM unnest(ARRAY['cosmus.user','cosmus.admin']) n
          WHERE NOT EXISTS (SELECT 1 FROM roles WHERE name=n);
        INSERT INTO role_has_permissions(role_id,permission_id)
          SELECT r.id,p.id FROM roles r, permissions p
          WHERE r.name='cosmus.user' AND p.name='cosmus.access' OR r.name='cosmus.admin' AND p.name LIKE 'cosmus.%'
          ON CONFLICT DO NOTHING;
    """)


def server(work, *arguments):
    done = subprocess.run([SERVER, "-n", *arguments], cwd=work, capture_output=True, text=True)
    if done.returncode:
        raise SystemExit(f"{arguments[0]} gagal: {(done.stdout + done.stderr)[-600:]}")
    return done.stdout + done.stderr


def register(work, name, *options):
    redirects = [part for port in (17811, 23811, 29811) for part in ("--redirect", f"http://127.0.0.1:{port}/callback")]
    text = server(work, "sso:client", name, "--public", *options, *redirects)
    return re.search(r"client_id=(\S+)", text).group(1)


def scenarios(work, devices):
    cosmus, second = register(work, "COSMUS", "--app", "cosmus"), register(work, "COSMUS dua", "--app", "cosmus")
    hrms = register(work, "HRMS")
    browsers = {person: Browser(person) for person in PEOPLE}
    owner = browsers["pemilik"]
    owner.visit(f"{BASE}/login")
    member = {p: sql(f"SELECT m.id FROM memberships m JOIN tenants t ON t.id=m.tenant_id "
                     f"WHERE m.email='{p}@contoh.id' AND t.slug='satu'") for p in PEOPLE}
    second_member = {p: sql(f"SELECT m.id FROM memberships m JOIN tenants t ON t.id=m.tenant_id "
                            f"WHERE m.email='{p}@contoh.id' AND t.slug='dua'") for p in PEOPLE}

    def access(person, slug, level):
        ids = member if slug == "satu" else second_member
        owner.change(f"/t/{slug}/members/{ids[person]}/apps/COSMUS", {"level": level}, "PUT")

    def device(name, client=cosmus):
        devices.append(Device(work, name, client))
        return devices[-1]

    ani = device("ani")
    _, answer = ani.sign_in(browsers["ani"])
    check("akun tanpa akses ditolak", answer.startswith("gagal SIGN_IN_FAILED"), answer)
    for person in PEOPLE[1:]:
        access(person, "satu", "user")
    access("ani", "dua", "user")

    # Dua akun pada satu profil OS.
    _, answer = ani.sign_in(browsers["eka"])
    check("masuk dengan akun SSO", answer.startswith("ok online"), answer)
    tenants = dict(pair.split("=") for pair in ani.ask("organisasi").split()[1:])
    other = ani.ask(f"buat {tenants['satu']} Milik Eka").removeprefix("ok ")
    ani.sign_in(browsers["ani"])
    tenants = dict(pair.split("=") for pair in ani.ask("organisasi").split()[1:])
    check("dua organisasi terbaca", sorted(tenants) == ["dua", "satu"], str(sorted(tenants)))
    listed, refused = ani.ask("daftar"), ani.ask(f"buka {other}")
    check("workspace akun lain tidak terlihat", listed == "ok " and refused.startswith("gagal NOT_FOUND"), refused)
    first = ani.ask(f"buat {tenants['satu']} PENANDA Satu").removeprefix("ok ")
    ani.ask(f"buat {tenants['dua']} PENANDA Dua")
    check("workspace terbuka sebagai pemilik", ani.ask(f"buka {first}") == "ok owner")

    # Akun yang sama di HRMS dan COSMUS: browser tidak meminta password lagi.
    pkce = "code_challenge=" + "a" * 43 + "&code_challenge_method=S256"
    app = urllib.parse.quote("http://127.0.0.1:17811/callback", safe="")
    try:
        browsers["budi"].visit(f"{BASE}/oauth/authorize?response_type=code&client_id={hrms}&redirect_uri={app}"
                               f"&scope=openid&state=s&nonce=n&{pkce}")
    except urllib.error.URLError:
        pass  # HRMS uji tidak punya listener. Yang dibutuhkan hanya sesi browsernya.
    budi, citra, dodi, eka = device("budi"), device("citra"), device("dodi"), device("eka", second)
    asked, answer = budi.sign_in(browsers["budi"])
    check("sesi HRMS dipakai tanpa password lagi", not asked and answer.startswith("ok online"), answer)
    for one, person in ((citra, "citra"), (dodi, "dodi"), (eka, "eka")):
        one.sign_in(browsers[person])
        tenant = one.ask("organisasi").split("=")[1]
        one.ask("buka " + one.ask(f"buat {tenant} Kerja {person}").removeprefix("ok "))

    # Lima pencabutan sekaligus. Tiap perangkat memakai jadwal verifikasi aplikasi yang sebenarnya.
    since = time.monotonic()
    access("ani", "satu", "none")
    browsers["budi"].change("/oauth/logout", {"client_id": hrms}, "POST")
    changed = {"current_password": PASSWORD, "password": PASSWORD + "x", "password_confirmation": PASSWORD + "x"}
    browsers["citra"].change("/account/password", changed, "PUT")
    access("dodi", "satu", "none")
    # Panel superadmin meminta 2FA, jadi penonaktifan memakai dua perubahan yang sama lewat database.
    sql(f"""UPDATE oauth_clients SET disabled_at=now() WHERE client_id='{second}';
            UPDATE oauth_tokens SET revoked_at=now()
              WHERE oauth_client_id=(SELECT id FROM oauth_clients WHERE client_id='{second}')""")
    for name, one, pattern in (
        ("satu organisasi dicabut, hanya workspace itu yang tertutup", ani, r"online .*terbuka=-$"),
        ("logout dari HRMS mengunci", budi, r"revoked alasan=grant_refused"),
        ("ganti password mengunci", citra, r"revoked alasan=grant_refused"),
        ("akses terakhir dicabut mengunci", dodi, r"revoked alasan=(no_access|grant_refused)"),
        ("client dinonaktifkan mengunci", eka, r"revoked alasan=client_disabled"),
    ):
        after, line = one.wait_for(pattern, since, LOCK_LIMIT)
        check(name, after is not None, f"{after:.0f} detik" if after else line)
    listed = ani.ask("daftar")
    check("organisasi lain tetap terbuka",
          "[PENANDA Satu akses=false] [PENANDA Dua akses=true]" in listed and ani.ask(f"buka {first}").startswith(
              "gagal TENANT_ACCESS_LOST"), listed)
    check("data tidak dihapus setelah dicabut", any((work / "data-dodi/workspaces").rglob("*.db")))
    access("dodi", "satu", "user")
    _, answer = dodi.sign_in(browsers["dodi"])
    check("data kembali setelah akses dipulihkan", dodi.ask("daftar") == "ok [Kerja dodi akses=true]", answer)

    # Proses dimatikan paksa, lalu dibuka lagi. Token yang tersimpan masih dapat dipakai satu kali.
    access("ani", "satu", "user")
    ani.kill()
    ani.start()
    check("terkunci saat dimulai", "kunci=Some(Started)" in ani.ask("keadaan"))
    after, line = ani.wait_for(r"online", time.monotonic() - 5, 20)
    check("sesi berlanjut setelah proses mati", after is not None, line)
    check("keluar mencabut token", ani.ask("keluar") == "ok Done")
    alive = sql("SELECT count(*) FROM oauth_tokens t JOIN users u ON u.id=t.user_id "
                "WHERE u.name='ani' AND t.revoked_at IS NULL")
    check("tidak ada token Ani yang tersisa di server", alive == "0", alive)

    markers = [b"PENANDA", b"contoh.id", b"SQLite format"]
    readable = [f"{path.name}: {marker.decode()}" for path in work.glob("data-*/**/*") if path.is_file()
                for marker in markers if marker in path.read_bytes()]
    check("berkas data tidak terbaca tanpa kunci", not readable, ", ".join(readable))


def main():
    if not SERVER.exists():
        raise SystemExit("SSO-AUTH belum dikompilasi: jalankan `cargo build` di folder SSO-AUTH")
    subprocess.run(["cargo", "build", "-q", "-p", "cosmus-app-core", "--example", "perangkat"], cwd=COSMUS, check=True)
    with socket.socket() as probe:
        if probe.connect_ex(("127.0.0.1", PORT)) == 0:
            raise SystemExit(f"port {PORT} sedang dipakai, pilih lain lewat COSMUS_UJI_PORT")
    work = pathlib.Path(tempfile.mkdtemp(prefix="cosmus-uji-sso-")).resolve()
    running, devices = None, []
    try:
        prepare(work)
        with open(work / "server.log", "w") as log:
            running = subprocess.Popen([SERVER, "serve"], cwd=work, stdout=log, stderr=log)
        for _ in range(60):
            try:
                urllib.request.urlopen(f"{BASE}/.well-known/jwks.json", timeout=1)
                break
            except OSError:
                time.sleep(0.25)
        scenarios(work, devices)
    finally:
        left = [device.clean() for device in devices]
        if running:
            running.terminate()
            running.wait()
        sql(f"DROP DATABASE IF EXISTS {DB} WITH (FORCE)", "postgres")
        shutil.rmtree(work)
        databases = sql("SELECT count(*) FROM pg_database WHERE datname LIKE 'cosmus_uji%'", "postgres")
        roles = sql("SELECT count(*) FROM pg_roles WHERE rolname LIKE 'cosmusuji%'", "postgres")
        vault = [line for line in left if line != "sisa vault: 0"]
        print(f"bersih: database={databases} role={roles} vault={'0' if not vault else vault} folder={work.exists()}")
    if failures:
        raise SystemExit(f"{len(failures)} gagal")
    print("LULUS semua")


if __name__ == "__main__":
    main()
