pub const QUAD: &str = r#"#version 300 es
precision highp float;
out vec2 uv;
void main(){vec2 p=vec2(float((gl_VertexID<<1)&2),float(gl_VertexID&2));uv=p;gl_Position=vec4(p*2.-1.,0,1);}
"#;

const HEADER: &str = r#"#version 300 es
precision highp float;
in vec2 uv;out vec4 color;
uniform vec2 resolution;uniform float time;uniform float dt;uniform float seed;
uniform float intensity;uniform vec3 accent;uniform vec3 secondary;uniform vec3 dark_accent;uniform sampler2D state;
uniform sampler2D bg_state;
uniform float wave_speed;uniform float reflectivity;
uniform float p1;uniform float p2;uniform float p3;uniform float cycle;
uniform float bg_opacity;
float hash(float n){return fract(sin(n*127.1+seed*311.7)*43758.5453);}
"#;

pub fn wave_frag() -> String {
    format!(
        "{HEADER}{}",
        r#"
void main(){
 vec2 d=1./resolution;vec2 h=texture(state,uv).rg;
 float lap=texture(state,uv+vec2(d.x,0)).r+texture(state,uv-vec2(d.x,0)).r
 +texture(state,uv+vec2(0,d.y)).r+texture(state,uv-vec2(0,d.y)).r-4.*h.r;
 float next=(2.*h.r-(1.-.004)*h.g+0.24*wave_speed*wave_speed*lap)/(1.+.004);
 float t_eff=time+1.2;
 float epoch=floor(t_eff/(2.0/p1));float age=mod(t_eff,2.0/p1);
 for(int i=0;i<4;i++){
  bool sync=mod(epoch,6.)>4.5;
  if(float(i)>=(sync?p3:1.))break;
  float a=6.2831853*float(i)/max(p3,1.)+epoch*.71;
  vec2 center=sync?vec2(.5)+vec2(cos(a),sin(a))*.22:vec2(.22+.56*hash(epoch+3.),.24+.52*hash(epoch+17.));
  if(sync)center.x=.5+(center.x-.5)*resolution.y/resolution.x;
  float r=length((uv-center)*resolution);
  next+=exp(-r*r/38.)*(1.-r*r/38.)*exp(-age*age/0.0025)*.18*p2;
 }
 float edge=smoothstep(0.,.10,min(min(uv.x,1.-uv.x),min(uv.y,1.-uv.y)));
 color=vec4(clamp(next,-1.,1.)*edge,h.r,0,1);
}
"#
    )
}

pub fn wave_view_frag() -> String {
    format!(
        "{HEADER}{}",
        r#"
void main(){vec2 d=1./resolution;
 float h=texture(state,uv).r;
 vec2 n=vec2(texture(state,uv+vec2(d.x,0)).r-texture(state,uv-vec2(d.x,0)).r,
 texture(state,uv+vec2(0,d.y)).r-texture(state,uv-vec2(0,d.y)).r);
 vec3 normal=normalize(vec3(-n*75.,1.));vec3 key=normalize(vec3(-.45,.65,1.));
 vec3 halfV=normalize(vec3(-.18,.28,1.));
 float diffuse=max(0.,dot(normal,key)-key.z);
 float flatSpec=pow(halfV.z,20.)+0.01;
 float spec=max(0.,pow(max(0.,dot(normal,halfV)),20.)-flatSpec);
 vec2 q=(uv-.5)*vec2(resolution.x/resolution.y,1.);
 float vignette=1.-smoothstep(.72,1.18,length(q));
 float edge=smoothstep(0.,.10,min(min(uv.x,1.-uv.x),min(uv.y,1.-uv.y)));
 vec3 waterCol=mix(vec3(.18,.22,.28),accent*1.8,0.78);
 vec3 specCol=mix(vec3(1.),secondary*1.6,0.50);
 vec3 litCol=waterCol*diffuse*2.1+specCol*spec*1.25+abs(h)*0.55*secondary;
 vec3 rgb=litCol*vignette*edge*intensity*(.55+.75*reflectivity);
 float fg=clamp((diffuse*3.2+spec*3.4+abs(h)*3.6)*vignette*edge,0.,1.);
 float a=mix(bg_opacity,1.0,fg);
 vec3 bg=texture(bg_state,uv).rgb;
 vec3 final_rgb=mix(bg,clamp(rgb,0.,1.),fg);
 color=vec4(final_rgb,a);
}
"#
    )
}

pub fn ink_frag() -> String {
    format!(
        "{HEADER}{}",
        r#"
void main(){
 vec2 q=(uv-.5)*vec2(resolution.x/resolution.y,1.);float r=length(q);
 float phase=mod(time,cycle)/cycle;
 float converge=smoothstep(.4,.65,phase)*(1.-smoothstep(.76,.92,phase));
 vec2 v=vec2(-q.y,q.x)*(.14+p2*.18)/(r+.18);
 v+=vec2(sin(q.y*7.+time*.35),cos(q.x*6.-time*.28))*.065;
 v-=q*converge*.26;
 vec2 sampleUV=uv-v*dt/vec2(resolution.x/resolution.y,1.);
 vec3 dye=texture(state,sampleUV).rgb*exp(-dt/(10.+p3*20.));
 float source=0.;
 vec3 inkCol=vec3(0.);
 for(int i=0;i<6;i++){
  if(float(i)>=p1)break;
  float a=float(i)*6.2831853/max(p1,1.)+sin(time*.22)*.45+seed*.31;
  vec2 pt=vec2(cos(a),sin(a))*(.28-.14*converge);
  float dist=length(q-pt);
  float emit=exp(-dist*dist/0.00028)*dt*26.*(1.-smoothstep(.77,.95,phase));
  vec3 c=mix(accent*1.65,secondary*1.75,mod(float(i),2.));
  inkCol+=c*emit;
  source+=emit;
 }
 vec3 outRgb=clamp(dye+inkCol,0.,.95);
 float alpha=clamp(max(outRgb.r,max(outRgb.g,outRgb.b))*2.4,0.,1.);
 color=vec4(outRgb,alpha);
}
"#
    )
}

pub fn ink_choreography_frag() -> String {
    ink_frag()
        .replace(
            "vec2 v=vec2(-q.y,q.x)*(.14+p2*.18)/(r+.18);",
            "float align=smoothstep(.16,.64,phase);\n vec2 v=vec2(-q.y*sign(q.x),abs(q.x))*(.22+p2*.12);",
        )
        .replace(
            "v+=vec2(sin(q.y*7.+time*.35),cos(q.x*6.-time*.28))*.065;",
            "v+=vec2(sin(q.y*7.+time*.35+seed),cos(q.x*6.-time*.28))*.055*(1.-align);",
        )
        .replace("v-=q*converge*.26;", "v-=q*.12;")
        .replace(
            "vec2 pt=vec2(cos(a),sin(a))*(.28-.14*converge);",
            "float side=mod(float(i),2.)<.5?-1.:1.;\n  vec2 pt=vec2(side*(.22+.02*floor(float(i)/2.)),-.20+.04*sin(time*.25));",
        )
}

pub fn composite_frag() -> String {
    format!(
        "{HEADER}{}",
        r#"
void main(){vec4 samp=texture(state,uv);vec3 c=samp.rgb;float fade=smoothstep(0.,.75,time);
 vec3 rgb=clamp((c*1.25+accent*0.08*max(c.r,max(c.g,c.b)))*intensity*fade,vec3(0),vec3(1.0));
 float fg=clamp(max(samp.a,max(c.r,max(c.g,c.b))*2.2),0.,1.);
 float a=mix(bg_opacity,1.0,fg);
 vec3 bg=texture(bg_state,uv).rgb;
 vec3 final_rgb=mix(bg,rgb,fg);
 color=vec4(final_rgb,a);}
"#
    )
}

pub const GEOM_VERT: &str = r#"#version 300 es
precision highp float;
layout(location=0) in vec3 pos;layout(location=1) in vec3 rgb;
out vec3 c;uniform vec2 resolution;
void main(){gl_Position=vec4(pos.x*resolution.y/resolution.x,pos.y,pos.z,1);c=rgb;}
"#;

pub const GEOM_FRAG: &str = r#"#version 300 es
precision highp float;
in vec3 c;out vec4 color;void main(){color=vec4(c,1);}
"#;

pub fn material_frag() -> String {
    format!(
        "{HEADER}{}",
        r#"
uniform int garden;uniform float droplet_count;uniform float roughness;
float smin(float a,float b,float k){float h=clamp(.5+.5*(b-a)/k,0.,1.);return mix(b,a,h)-k*h*(1.-h);}
vec3 center(int i){float fi=float(i);float a=fi*2.399963+seed*.17;float phase=mod(time+16.,80.)/80.;
 float merge=smoothstep(.05,.52,phase)*(1.-smoothstep(.70,.95,phase));
 if(garden==1)return vec3(cos(a),.22*sin(a*1.3+time*.22),sin(a))*(.62*(1.-merge*0.75));
 return vec3(.44*cos(a+time*.22),.24*sin(a*1.7+time*.16),.30*sin(a+time*.22));}
float field(vec3 p){float d=10.;float phase=mod(time+16.,80.)/80.;float merge=smoothstep(.05,.52,phase)*(1.-smoothstep(.70,.95,phase));
 for(int i=0;i<16;i++){if(float(i)>=droplet_count)break;vec3 c=center(i);float r=garden==1?.11*mix(1.,pow(droplet_count,1./3.),merge*0.75):.20;
 float q=length(p-c)-r;
 if(garden==0){vec3 c2=center((i+1)%int(droplet_count));vec3 ab=c2-c;float h=clamp(dot(p-c,ab)/dot(ab,ab),0.,1.);q=min(q,length(p-c-ab*h)-.085);}
 d=smin(d,q,garden==1?.07:.19);}
 return d;}
void main(){vec2 q=(uv-.5)*vec2(resolution.x/resolution.y,1.);vec3 ro=vec3(0,.55,2.45),rd=normalize(vec3(q*1.6,-2.2));
 float t=0.;bool hit=false;vec3 p;
 for(int k=0;k<72;k++){p=ro+rd*t;float d=field(p);if(d<.0015){hit=true;break;}t+=max(d*.7,.001);if(t>5.)break;}
 vec3 col=vec3(0);
 if(hit){float e=.002;vec3 n=normalize(vec3(field(p+vec3(e,0,0))-field(p-vec3(e,0,0)),field(p+vec3(0,e,0))-field(p-vec3(0,e,0)),field(p+vec3(0,0,e))-field(p-vec3(0,0,e))));
 vec3 l=normalize(vec3(-.6,1.,1.));vec3 l2=normalize(vec3(.7,-.3,.8));
 float diff=max(0.,dot(n,l));float diff2=max(0.,dot(n,l2))*.45;
 float spec=pow(max(0.,dot(reflect(rd,n),l)),mix(60.,14.,roughness));
 float rim=pow(1.-max(0.,dot(n,-rd)),2.4);
 vec3 baseTint=garden==1?mix(vec3(.16,.18,.22),accent*0.60,0.45):mix(vec3(.04,.045,.06),accent*0.30,0.40);
 vec3 specTint=mix(vec3(.92,.95,1.0),accent*1.6,0.35);
 vec3 rimTint=mix(secondary*1.4,accent*1.6,0.50);
 col=baseTint*(0.16+diff*0.78+diff2)+specTint*spec*1.10+rimTint*rim*1.05;
 }
 float fg=hit?1.0:0.0;
 float a=mix(bg_opacity,1.0,fg);
 vec3 bg=texture(bg_state,uv).rgb;
 vec3 outCol=mix(bg,clamp(col*intensity*smoothstep(0.,0.9,time),0.,.94),fg);
 color=vec4(outCol,a);}
"#
    )
}

pub fn cosmic_frag() -> String {
    format!(
        "{HEADER}{}",
        r#"
uniform float star_density;uniform float lensing;
float hash21(vec2 p){p=fract(p*vec2(123.34,456.21)+seed*17.1);p+=dot(p,p+45.32);return fract(p.x*p.y);}
float cnoise(vec2 p){vec2 i=floor(p);vec2 f=fract(p);f=f*f*(3.-2.*f);
 return mix(mix(hash21(i),hash21(i+vec2(1,0)),f.x),mix(hash21(i+vec2(0,1)),hash21(i+vec2(1,1)),f.x),f.y);}
float cfbm(vec2 p){float v=0.,a=.5;mat2 rot=mat2(.8,-.6,.6,.8);
 for(int i=0;i<4;i++){v+=a*cnoise(p);p=rot*p*2.;a*=.5;}return v;}
float stars(vec2 p,float layer){vec2 id=floor(p);vec2 f=fract(p);float h=fract(sin(dot(id,vec2(127.1,311.7))+layer*43.+seed*17.)*43758.5453);
 if(h>star_density*.85)return 0.;vec2 pt=vec2(fract(h*73.),fract(h*119.));float d=length(f-pt);
 float footprint=clamp(dot(fwidth(p),fwidth(p))*.2,.001,.014);return exp(-d*d/max(.001+.001*h,footprint))*(.3+.7*h);}
void main(){
 vec2 p=(uv-.5)*vec2(resolution.x/resolution.y,1.);p+=vec2(sin(time*.02),cos(time*.015))*.015;
 float r=length(p);float rs=.17;
 float deflection=lensing*(rs*.45)/(r*r+.002);vec2 lensed=p*(1.-deflection*.08);
 float s=stars(lensed*55.,1.)+stars(lensed*110.+3.1,2.)*.5;
 vec3 col=vec3(.5,.55,.6)*s*smoothstep(rs*1.05,rs*1.25,r);
 float tilt=.28;vec2 pDisk=vec2(p.x,p.y/tilt);float rDisk=length(pDisk);float phi=atan(pDisk.y,pDisk.x);
 float angVel=.85/(rDisk*sqrt(rDisk)+.08);float diskTime=time*.6+angVel;
 vec2 plasmaUv=vec2(rDisk*4.-time*.1,phi*3.+diskTime);float plasma=cfbm(plasmaUv);
 float doppler=1.-.45*(p.x/(r+.05));
 float rIn=rs*1.25,rOut=rs*3.4;
 float diskMask=smoothstep(rIn,rIn+.06,rDisk)*(1.-smoothstep(rOut*.6,rOut,rDisk));
 float rLensTop=length(vec2(p.x,(abs(p.y)-rs*.7)/(tilt*.6)));
 float lensedRing=smoothstep(rs*1.1,rs*1.3,rLensTop)*(1.-smoothstep(rs*1.8,rs*2.8,rLensTop));
 float diskDensity=diskMask*(.6+.4*plasma)*doppler;
 float haloDensity=lensedRing*(.4+.3*plasma)*(1.-smoothstep(0.,rs*.4,abs(p.x)))*.8;
 float photonRing=exp(-pow((r-rs*1.12)/.007,2.))*1.8+exp(-pow((r-rs*1.05)/.0035,2.))*1.2;
 vec3 plasmaColor=mix(vec3(1.,.65,.32),vec3(1.,.92,.78),plasma*.7+photonRing*.3);
 plasmaColor=mix(plasmaColor,accent*1.8,0.65);
 col+=plasmaColor*(diskDensity*1.5+haloDensity*1.0)+mix(vec3(1.,.85,.85),secondary*1.6,0.60)*photonRing*doppler;
 float glow=exp(-r*3.8)*.40+exp(-r*8.5)*.55;
 float innerGlow=glow*(1.-smoothstep(rs,rs+.02,r));
 col+=mix(vec3(.6,.1,.1),accent*1.5,0.65)*innerGlow;
 col*=smoothstep(rs*.96,rs*1.02,r)*(1.-smoothstep(.8,1.4,r))*intensity*smoothstep(0.,2.5,time);
 float fg=clamp((diskDensity*1.4+haloDensity+photonRing+innerGlow*1.5)*1.8,0.,1.);
 float a=mix(bg_opacity,1.0,fg);
 vec3 bg=texture(bg_state,uv).rgb;
 vec3 outCol=mix(bg,clamp(col,0.,1.),fg);
 color=vec4(outCol,a);
}
"#
    )
}

pub fn sand_step_frag() -> String {
    format!(
        "{HEADER}{}",
        r#"
uniform float tines;uniform float groove_depth;
vec2 path(float t){float a=clamp(mod(t,48.)/26.,0.,1.)*6.2831853;float family=mod(floor(seed),3.);
 if(family<.5)return vec2(cos(a),sin(a*2.))*.36;
 if(family<1.5)return vec2(cos(a),sin(a))*(.30+.11*cos(a*5.));
 return vec2(cos(a*3.),sin(a*2.))*.35;}
float sdseg(vec2 p,vec2 a,vec2 b){vec2 ab=b-a;return length(p-a-ab*clamp(dot(p-a,ab)/max(dot(ab,ab),.000001),0.,1.));}
void main(){vec2 q=(uv-.5)*vec2(resolution.x/resolution.y,1.);float te=time*2.2;vec2 a=path(te-dt*2.2),b=path(te);vec2 tangent=normalize(path(te+.05)-path(te-.05)+.000001);vec2 normal=vec2(-tangent.y,tangent.x);
 float h=texture(state,uv).r;float groove=0.;
 if(mod(te,48.)<26.)for(int i=0;i<14;i++){if(float(i)>=tines)break;vec2 offset=normal*(float(i)-(tines-1.)*.5)*.015;
 float d=sdseg(q,a+offset,b+offset);groove=min(groove,-exp(-d*d/.000016)*.085*groove_depth);}
 h=min(h,groove);h*=exp(-dt*smoothstep(38.,46.,mod(te,48.))*1.1);color=vec4(h,0,0,1);}
"#
    )
}

pub fn sand_view_frag() -> String {
    format!(
        "{HEADER}{}",
        r#"
void main(){vec2 d=1./resolution;float h=texture(state,uv).r;vec2 n=vec2(texture(state,uv+vec2(d.x,0)).r-texture(state,uv-vec2(d.x,0)).r,texture(state,uv+vec2(0,d.y)).r-texture(state,uv-vec2(0,d.y)).r);
 vec3 normal=normalize(vec3(n*52.,1.));vec3 key=normalize(vec3(-.5,.7,1.));vec3 rimKey=normalize(vec3(.5,-.4,1.));
 float lit=max(0.,dot(normal,key)-key.z);
 float rim=max(0.,dot(normal,rimKey)-rimKey.z)*.65;
 float vignette=1.-smoothstep(.48,.78,length(uv-.5));
 vec3 sandLit=mix(vec3(.45,.48,.52),accent*1.8,0.68)*lit*2.8+secondary*1.2*rim+abs(h)*2.5*accent;
 vec3 col=sandLit*vignette;
 vec3 rgb=col*intensity*smoothstep(0.,.7,time);
 float fg=clamp((lit*4.0+abs(h)*6.5+rim*2.2)*vignette,0.,1.);
 float a=mix(bg_opacity,1.0,fg*vignette);
 vec3 bg=texture(bg_state,uv).rgb;
 vec3 outCol=mix(bg,clamp(rgb,0.,1.),fg*vignette);
 color=vec4(outCol,a);}
"#
    )
}

pub const MACHINE_VERT: &str = r#"#version 300 es
precision highp float;
layout(location=0) in vec3 pos;layout(location=1) in vec3 normal;
layout(location=2) in vec3 rgb;layout(location=3) in float part;
uniform sampler2D parts;uniform vec2 resolution;uniform float time;uniform float camera_angle;
out vec3 n;out vec3 c;
vec3 camera(vec3 p){
 float yaw=camera_angle+.10*sin(time*.009),pitch=.62+.035*sin(time*.007);
 p=vec3(p.x*cos(yaw)+p.z*sin(yaw),p.y,-p.x*sin(yaw)+p.z*cos(yaw));
 return vec3(p.x,p.y*cos(pitch)-p.z*sin(pitch),p.y*sin(pitch)+p.z*cos(pitch));
}
void main(){
 int i=int(part+.5);vec4 a=texelFetch(parts,ivec2(0,i),0);vec4 b=texelFetch(parts,ivec2(1,i),0);vec4 d=texelFetch(parts,ivec2(2,i),0);
 float t=mod(time,95.);float u=smoothstep(a.w*.18,a.w*.18+2.2,t)*(1.-smoothstep(82.-a.w*.05,90.-a.w*.05,t));
 float run=max(0.,t-5.5);float angle=run*.45*(b.w>.5?-1.:1.)+(b.w>.5?3.14159265/32.:0.);
 vec3 p=pos;vec3 nn=normal;
 if(d.x>.5){mat2 rot=mat2(cos(angle),sin(angle),-sin(angle),cos(angle));p.xy=rot*p.xy;nn.xy=rot*nn.xy;}
 p=camera(p+a.xyz+b.xyz*(1.-u));n=camera(nn);c=rgb;
 float perspective=3.3/(3.3-p.z);p.xy*=perspective*1.35;
 gl_Position=vec4(p.x*resolution.y/resolution.x,p.y,-p.z*.25,1.);
}
"#;

pub const MACHINE_FRAG: &str = r#"#version 300 es
precision highp float;
in vec3 n;in vec3 c;out vec4 color;uniform float intensity;uniform float time;uniform vec3 accent;uniform float finish;
void main(){vec3 nn=normalize(n);float light=max(0.,dot(nn,normalize(vec3(-.35,.65,1.))));
 float fill=max(0.,dot(nn,normalize(vec3(.6,-.25,.75))))*.40;
 float spec=pow(max(0.,dot(nn,normalize(vec3(-.15,.30,.942)))),mix(10.,48.,finish));
 float rim=pow(1.-abs(nn.z),2.2)*.42;
 vec3 matCol=mix(c*1.45,c*accent*2.4+accent*0.14,0.68);vec3 specCol=mix(vec3(1.),accent*1.6,0.55);
 vec3 col=matCol*(0.26+0.72*light+fill*0.35)+specCol*(spec*0.50)+accent*(rim*0.75);
 color=vec4(clamp(col*intensity*smoothstep(0.,1.2,mod(time,95.))*(1.-smoothstep(91.,95.,mod(time,95.))),0.,.92),1.);}
"#;

pub const WORLD_VERT: &str = r#"#version 300 es
precision highp float;layout(location=0) in vec3 pos;layout(location=1) in vec3 normal;layout(location=2) in vec3 rgb;
uniform vec2 resolution;uniform float time;out vec3 n;out vec3 c;
vec3 camera(vec3 p){float y=.32+.07*sin(time*.007),x=.65;
p=vec3(p.x*cos(y)+p.z*sin(y),p.y,-p.x*sin(y)+p.z*cos(y));return vec3(p.x,p.y*cos(x)-p.z*sin(x),p.y*sin(x)+p.z*cos(x));}
void main(){vec3 p=camera(pos);n=camera(normal);c=rgb;p.xy*=3.5/(3.5-p.z);gl_Position=vec4(p.x*resolution.y/resolution.x,p.y,-p.z*.23,1);}
"#;

pub const WORLD_FRAG: &str = r#"#version 300 es
precision highp float;in vec3 n;in vec3 c;out vec4 color;uniform float intensity;uniform vec3 accent;uniform vec3 secondary;
void main(){vec3 nn=normalize(n);float l=max(0.,dot(nn,normalize(vec3(-.4,.7,1.))));
float l2=max(0.,dot(nn,normalize(vec3(.6,-.2,.7))))*.4;
float s=pow(max(0.,dot(nn,normalize(vec3(-.1,.3,1.)))),22.);
float rim=pow(1.-abs(nn.z),2.2)*.45;
vec3 matCol=mix(c*1.45,c*accent*2.4+accent*0.14,0.68);vec3 specCol=mix(vec3(1.),secondary*1.6,0.55);
vec3 lit=matCol*(0.26+0.72*l+l2*0.35)+specCol*(s*0.48)+secondary*(rim*0.75);color=vec4(clamp(lit*intensity,0.,0.92),1);}
"#;
