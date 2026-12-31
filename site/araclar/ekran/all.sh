# all pictures: ./all.sh tr dark   (the queue worker of blog starts with "start": workers = ["queue"] in home/sunucuk.toml)
cd "$(dirname "$0")"; L=$1 T=$2
sed -i "s/^language = .*/language = \"$L\"/; s/^theme = .*/theme = \"$T\"/" home/sunucuk.toml
[ $L = tr ] && Y=437 || Y=400  # "Laravel" in the service list
[ $L = tr ] && N="Örnek Geliştirici" || N="Sample Developer"
printf '[user]\n\tname = %s\n\temail = ornek@example.com\n[init]\n\tdefaultBranch = main\n' "$N" > gitconfig
cp tmp/laravel-$L.log home/www/blog/storage/logs/laravel.log
c() { echo "move $1 $2;down $1 $2;up $1 $2"; }
./shot.sh "wait 1500;run start;wait 8000;wait 4000;run page:laravel;wait 2000;shot shots/hero-$L-$T.bmp;$(c 340 385);wait 2500;move 620 500;scroll 2000;wait 800;shot shots/health-$L-$T.bmp;run page:sites;wait 1500;shot shots/sites-$L-$T.bmp;$(c 1169 737);wait 3000;shot shots/toml-$L-$T.bmp;key Escape;wait 500;$(c 500 540);wait 1000;$(c 1169 805);wait 5000;shot shots/git-$L-$T.bmp;key Escape;wait 500;run page:logs;wait 1000;$(c 340 325);wait 700;$(c 323 $Y);wait 1200;shot shots/logs-$L-$T.bmp;run page:database;wait 2500;shot shots/db-$L-$T.bmp"
