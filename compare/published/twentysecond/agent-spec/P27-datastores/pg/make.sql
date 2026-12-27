create table user_profiles (user_id text primary key, name text not null, email text not null, preferences jsonb not null);
insert into user_profiles values ('u1','Ana','ana@x.example','{"theme":"dark","language":"de"}'),('u2','Bo','bo@x.example','{"theme":"light","language":"en"}');
create table plan (user_id text references user_profiles, tier text, score double precision);
insert into plan values ('u1','gold',0.5),('u2','free',0.25);
